mod entry;
mod recording;
mod turns;

use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::AtomicUsize},
    time::Duration,
};

use hyper::{
    Method, Request, Response,
    body::{Body, Bytes},
    header::{
        ACCEPT_ENCODING, AUTHORIZATION, CACHE_CONTROL, COOKIE, HOST, HeaderValue, PRAGMA, RANGE,
        UPGRADE,
    },
    http::uri::Authority,
};
use tokio::time::timeout;

pub use self::recording::Recorded;
use self::{
    entry::{Entry, Head},
    recording::Recording,
    turns::{Place, Turn, Turns},
};
use crate::{cache_control::Directives, lru::Lru};

/// All answers together, for all sites of a configuration, with everything they need.
const LARGEST_TOTAL: usize = 64 << 20;
/// Larger bodies are not kept.
const LARGEST_ANSWER: usize = 1 << 20;
/// All answers together that are still arriving.
const LARGEST_RECORDING: usize = 16 << 20;
/// Address and `Accept-Encoding`. Requests with longer ones do not use the cache, because each
/// that waits has a copy.
const LONGEST_KEY: usize = 8 << 10;
/// How long a request waits for the same answer that another one is getting. A client that
/// reads slowly must not delay the others for long.
const PATIENCE: Duration = Duration::from_secs(2);

type Key = Arc<[u8]>;

/// Answers of backends in memory, reused as long as the backend allows (ADR-0032, ADR-0044).
pub struct Cache {
    kept: Mutex<Kept>,
    /// Bytes of answers that are still arriving.
    recording: AtomicUsize,
    turns: Arc<Turns>,
}

struct Kept {
    entries: Lru<Key, Arc<Entry>>,
    cleared: u64,
}

impl Default for Cache {
    fn default() -> Self {
        Self {
            kept: Mutex::new(Kept {
                entries: Lru::new(LARGEST_TOTAL),
                cleared: 0,
            }),
            recording: AtomicUsize::default(),
            turns: Arc::default(),
        }
    }
}

impl Cache {
    /// Also forgets the answers that are still arriving.
    pub fn clear(&self) {
        let mut kept = self.lock();
        kept.entries.clear();
        kept.cleared += 1;
    }

    /// The answer, if a fresh one is kept or another request is just getting it.
    pub async fn find(&self, lookup: &mut Lookup) -> Option<Response<Bytes>> {
        let answer = self.answer(lookup);
        if answer.is_some() || !lookup.may_wait {
            return answer;
        }
        match self.turns.enter(&lookup.key) {
            Place::First(turn) => lookup.turn = Some(turn),
            Place::Behind(first) => {
                // It only closes, nobody ever gets a permit.
                let _ = timeout(PATIENCE, first.acquire()).await;
            }
            Place::Alone => return None,
        }
        self.answer(lookup)
    }

    fn answer(&self, lookup: &mut Lookup) -> Option<Response<Bytes>> {
        let entry = {
            let mut kept = self.lock();
            lookup.cleared = kept.cleared;
            kept.entries.get(&lookup.key)?.clone()
        };
        entry.answer(&lookup.request)
    }

    fn insert(&self, key: Key, entry: Entry, cleared: u64) {
        let size = size_of_head(&key, &entry.head) + entry.body.len();
        let mut kept = self.lock();
        if kept.cleared == cleared {
            kept.entries.insert(key, Arc::new(entry), size);
        }
    }

    fn lock(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The request in the head contains the text of the key again.
fn size_of_head(key: &Key, head: &Head) -> usize {
    2 * key.len() + head.size
}

/// What decides whether a kept answer fits a request.
pub struct Lookup {
    key: Key,
    /// Only what the rules look at, the same for HTTP/1 and HTTP/2.
    request: Request<()>,
    may_store: bool,
    may_wait: bool,
    cleared: u64,
    /// Others wait for the answer to this request.
    turn: Option<Turn>,
}

impl Lookup {
    /// `None` for requests that are never answered from the cache. A body could change the
    /// answer without being part of the key. `site` is different for each site, because another
    /// listener can have another one for the same host.
    pub fn new<B: Body>(
        request: &Request<B>,
        site: usize,
        scheme: &str,
        authority: &Authority,
    ) -> Option<Self> {
        let headers = request.headers();
        let method = request.method();
        let personal = [AUTHORIZATION, COOKIE, RANGE, UPGRADE]
            .iter()
            .any(|name| headers.contains_key(name));
        if personal
            || !request.body().is_end_stream()
            || !matches!(*method, Method::GET | Method::HEAD)
        {
            return None;
        }
        let path = request.uri().path_and_query()?;
        let mut key = format!("{site} {scheme}://{authority}{path}").into_bytes();

        // A HEAD request can be answered with the head of a kept GET.
        let mut view = Request::get(path.as_str()).body(()).ok()?;
        let host = HeaderValue::from_str(authority.as_str()).ok()?;
        view.headers_mut().insert(HOST, host);
        if headers.contains_key(ACCEPT_ENCODING) {
            let codings = headers.get_all(ACCEPT_ENCODING).iter();
            let codings: Vec<&[u8]> = codings.map(HeaderValue::as_bytes).collect();
            let codings = codings.join(&b", "[..]);
            key.push(b' ');
            key.extend_from_slice(&codings);
            let codings = HeaderValue::from_bytes(&codings).ok()?;
            view.headers_mut().insert(ACCEPT_ENCODING, codings);
        }

        if key.len() > LONGEST_KEY {
            return None;
        }

        let directives = Directives::of(headers)?;
        // Only `Pragma: no-cache` has a meaning.
        let wanted = match headers.contains_key(PRAGMA) {
            true => "no-cache",
            false => directives.as_str(),
        };
        if !wanted.is_empty() {
            let wanted = HeaderValue::from_str(wanted).ok()?;
            view.headers_mut().insert(CACHE_CONTROL, wanted);
        }
        let may_store = method == Method::GET && !directives.contain(&["no-store"]);
        Some(Self {
            key: key.into(),
            may_store,
            may_wait: may_store && !view.headers().contains_key(CACHE_CONTROL),
            request: view,
            cleared: 0,
            turn: None,
        })
    }

    /// Keeps the answer when its body has arrived completely, if the rules allow it.
    pub fn record<B: Body>(
        mut self,
        cache: Arc<Cache>,
        response: Response<B>,
    ) -> Response<Recorded<B>> {
        // What the client wanted says nothing about the answer.
        self.request.headers_mut().remove(CACHE_CONTROL);
        let head = match self.may_store {
            true => Head::of(&self.request, &response),
            false => None,
        };
        let turn = self.turn.take();
        let recording = match (head, turn) {
            (Some(head), turn) => Recording::new(cache, head, self.key, self.cleared, turn),
            (None, Some(turn)) => {
                turn.cannot_be_shared();
                None
            }
            (None, None) => None,
        };
        response.map(|body| Recorded::new(body, recording))
    }
}
