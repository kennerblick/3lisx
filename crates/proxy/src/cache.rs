use std::{
    collections::{HashMap, VecDeque},
    pin::Pin,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    task::{Context, Poll, ready},
    time::{Duration, SystemTime},
};

use http_cache_semantics::{BeforeRequest, CacheOptions, CachePolicy};
use hyper::{
    HeaderMap, Method, Request, Response,
    body::{Body, Bytes, Frame, SizeHint},
    header::{
        ACCEPT_ENCODING, AUTHORIZATION, CONTENT_LENGTH, COOKIE, HOST, HeaderValue, RANGE,
        SET_COOKIE, UPGRADE, VARY,
    },
    http::uri::Authority,
};

/// All answers together, for all sites of a configuration.
const LARGEST_TOTAL: usize = 64 << 20;
/// Larger answers are not kept.
const LARGEST_ANSWER: usize = 1 << 20;

/// Answers of backends in memory, reused as long as the backend allows (ADR-0032).
/// When it is full, the oldest entries go first.
#[derive(Default)]
pub struct Cache(Mutex<Entries>);

#[derive(Default)]
struct Entries {
    by_key: HashMap<String, Arc<Entry>>,
    /// Keys in the order they were added.
    order: VecDeque<String>,
    size: usize,
}

struct Entry {
    policy: CachePolicy,
    body: Bytes,
}

impl Cache {
    pub fn clear(&self) {
        *self.lock() = Entries::default();
    }

    /// The answer, if a fresh one is kept.
    pub fn answer(&self, lookup: &Lookup) -> Option<Response<Bytes>> {
        let entry = self.lock().by_key.get(&lookup.key)?.clone();
        match entry
            .policy
            .before_request(&lookup.request, SystemTime::now())
        {
            BeforeRequest::Fresh(head) => Some(Response::from_parts(head, entry.body.clone())),
            BeforeRequest::Stale { .. } => None,
        }
    }

    fn insert(&self, key: String, entry: Entry) {
        let size = key.len() + entry.body.len();
        let mut entries = self.lock();
        match entries.by_key.insert(key.clone(), Arc::new(entry)) {
            Some(old) => entries.size = entries.size.saturating_sub(old.body.len() + key.len()),
            None => entries.order.push_back(key),
        }
        entries.size += size;
        while entries.size > LARGEST_TOTAL {
            let Some(oldest) = entries.order.pop_front() else {
                break;
            };
            if let Some(old) = entries.by_key.remove(&oldest) {
                entries.size = entries.size.saturating_sub(old.body.len() + oldest.len());
            }
        }
    }

    fn lock(&self) -> MutexGuard<'_, Entries> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What decides whether a kept answer fits a request.
pub struct Lookup {
    key: String,
    /// Only what the rules look at, the same for HTTP/1 and HTTP/2.
    request: Request<()>,
    may_store: bool,
}

impl Lookup {
    /// `None` for requests that are never answered from the cache.
    pub fn new<B>(request: &Request<B>, scheme: &str, authority: &Authority) -> Option<Self> {
        let headers = request.headers();
        let method = request.method();
        let personal = [AUTHORIZATION, COOKIE, RANGE, UPGRADE]
            .iter()
            .any(|name| headers.contains_key(name));
        if personal || !matches!(*method, Method::GET | Method::HEAD) {
            return None;
        }
        let path = request.uri().path_and_query()?;
        let codings = values(headers, ACCEPT_ENCODING).join(", ");
        let key = format!("{scheme}://{authority}{path} {codings}");

        // A HEAD request can be answered with the head of a kept GET.
        let mut view = Request::get(path.as_str()).body(()).ok()?;
        *view.headers_mut() = headers.clone();
        let host = HeaderValue::from_str(authority.as_str()).ok()?;
        view.headers_mut().insert(HOST, host);
        Some(Self {
            key,
            request: view,
            may_store: method == Method::GET,
        })
    }

    /// Keeps the answer when its body has arrived completely, if the rules allow it.
    pub fn record<B: Body>(
        self,
        cache: Arc<Cache>,
        response: Response<B>,
    ) -> Response<Recorded<B>> {
        let options = CacheOptions {
            cache_heuristic: 0.0,
            immutable_min_time_to_live: Duration::ZERO,
            ..CacheOptions::default()
        };
        let policy = CachePolicy::new_options(&self.request, &response, SystemTime::now(), options);
        let recording =
            (self.may_store && may_store(&policy, response.headers())).then(|| Recording {
                cache,
                key: self.key,
                policy,
                body: Vec::new(),
            });
        response.map(|body| Recorded { body, recording })
    }
}

/// Only answers the backend marked as reusable for everybody, for a known time.
fn may_store(policy: &CachePolicy, headers: &HeaderMap) -> bool {
    let length = headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok()?.parse::<usize>().ok());
    let varies_little = values(headers, VARY)
        .iter()
        .flat_map(|value| value.split(','))
        .all(|name| name.trim().eq_ignore_ascii_case("accept-encoding"));
    policy.is_storable()
        && policy.time_to_live(SystemTime::now()) > Duration::ZERO
        && !headers.contains_key(SET_COOKIE)
        && varies_little
        && length.is_none_or(|length| length <= LARGEST_ANSWER)
}

fn values(headers: &HeaderMap, name: impl hyper::header::AsHeaderName) -> Vec<&str> {
    let values = headers.get_all(name).iter();
    values
        .map(|value| value.to_str().unwrap_or("\u{fffd}"))
        .collect()
}

/// A body that is passed on unchanged and kept in the cache at its end.
pub struct Recorded<B: Body> {
    body: B,
    recording: Option<Recording>,
}

struct Recording {
    cache: Arc<Cache>,
    key: String,
    policy: CachePolicy,
    body: Vec<u8>,
}

impl<B: Body> Recorded<B> {
    pub fn new(body: B) -> Self {
        Self {
            body,
            recording: None,
        }
    }

    fn finish(&mut self) {
        if let Some(recording) = self.recording.take() {
            let entry = Entry {
                policy: recording.policy,
                body: recording.body.into(),
            };
            recording.cache.insert(recording.key, entry);
        }
    }
}

impl<B: Body<Data = Bytes> + Unpin> Body for Recorded<B> {
    type Data = Bytes;
    type Error = B::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, B::Error>>> {
        let frame = ready!(Pin::new(&mut self.body).poll_frame(context));
        match &frame {
            Some(Ok(frame)) => match (frame.data_ref(), &mut self.recording) {
                (Some(data), Some(recording))
                    if recording.body.len() + data.len() <= LARGEST_ANSWER =>
                {
                    recording.body.extend_from_slice(data);
                }
                // Too large, or trailers, which are not kept.
                _ => self.recording = None,
            },
            Some(Err(_)) => self.recording = None,
            None => self.finish(),
        }
        Poll::Ready(frame)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

/// The server stops asking for frames once the body says it has ended.
impl<B: Body> Drop for Recorded<B> {
    fn drop(&mut self) {
        if self.body.is_end_stream() {
            self.finish();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(size: usize) -> Entry {
        let request = Request::get("/").body(()).unwrap();
        let response = Response::builder()
            .header("cache-control", "max-age=60")
            .body(())
            .unwrap();
        Entry {
            policy: CachePolicy::new(&request, &response),
            body: vec![0; size].into(),
        }
    }

    #[test]
    fn the_oldest_answers_make_room() {
        let cache = Cache::default();
        for number in 0..70 {
            cache.insert(number.to_string(), entry(LARGEST_ANSWER));
        }
        cache.insert("69".into(), entry(10));
        let entries = cache.lock();
        assert!(entries.size <= LARGEST_TOTAL);
        assert!(!entries.by_key.contains_key("0") && !entries.by_key.contains_key("6"));
        assert!(entries.by_key.contains_key("7") && entries.by_key.contains_key("69"));
        assert_eq!(entries.order.len(), entries.by_key.len());
        let sizes: usize = entries
            .by_key
            .iter()
            .map(|(k, e)| k.len() + e.body.len())
            .sum();
        assert_eq!(entries.size, sizes);
    }
}
