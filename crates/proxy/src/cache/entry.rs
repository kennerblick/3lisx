use std::time::{Duration, SystemTime};

use http_cache_semantics::{BeforeRequest, CacheOptions, CachePolicy};
use hyper::{
    HeaderMap, Request, Response, StatusCode,
    body::Bytes,
    header::{
        AGE, CACHE_CONTROL, CONTENT_LENGTH, DATE, EXPIRES, HeaderValue, PRAGMA, SET_COOKIE, VARY,
    },
};

use super::LARGEST_ANSWER;
use crate::cache_control::Directives;

/// What an entry and one of its headers need besides their texts, measured in
/// `tests/cache_memory.rs`.
const ENTRY: usize = 3 << 10;
const HEADER: usize = 200;
/// Real ones are much shorter, and each directive needs memory of its own.
const LONGEST_DIRECTIVES: usize = 1 << 10;

/// The head of an answer that may be given to everybody, for a known time.
pub struct Head {
    status: StatusCode,
    headers: HeaderMap,
    /// Contains only the headers that decide whether the answer is fresh.
    policy: CachePolicy,
    /// In memory.
    pub size: usize,
}

pub struct Entry {
    pub head: Head,
    pub body: Bytes,
}

impl Head {
    /// `None` if the backend did not mark the answer as reusable for everybody.
    pub fn of<B>(request: &Request<()>, response: &Response<B>) -> Option<Self> {
        let headers = response.headers();
        if headers.contains_key(SET_COOKIE) || !varies_little(headers) || is_too_large(headers) {
            return None;
        }
        let view = relevant(response)?;
        let options = CacheOptions {
            cache_heuristic: 0.0,
            immutable_min_time_to_live: Duration::ZERO,
            ..CacheOptions::default()
        };
        let now = SystemTime::now();
        let policy = CachePolicy::new_options(request, &view, now, options);
        let may_store = policy.is_storable() && policy.time_to_live(now) > Duration::ZERO;
        may_store.then(|| Self {
            status: response.status(),
            size: ENTRY + size(request.headers()) + size(view.headers()) + size(headers),
            headers: copy(headers),
            policy,
        })
    }
}

impl Entry {
    /// The answer, if it is still fresh enough for the request.
    pub fn answer(&self, request: &Request<()>) -> Option<Response<Bytes>> {
        let now = SystemTime::now();
        let BeforeRequest::Fresh(times) = self.head.policy.before_request(request, now) else {
            return None;
        };
        let mut response = Response::new(self.body.clone());
        *response.status_mut() = self.head.status;
        *response.headers_mut() = self.head.headers.clone();
        for name in [AGE, DATE] {
            if let Some(value) = times.headers.get(&name) {
                response.headers_mut().insert(name, value.clone());
            }
        }
        Some(response)
    }
}

/// What the rules look at. The directives are in lower case, because
/// `http-cache-semantics` overlooks `Private`.
fn relevant<B>(response: &Response<B>) -> Option<Response<()>> {
    let headers = response.headers();
    let directives = Directives::of(headers)?;
    if directives.as_str().len() > LONGEST_DIRECTIVES {
        return None;
    }
    let mut view = Response::new(());
    *view.status_mut() = response.status();
    if directives.is_empty() {
        // Only `Pragma: no-cache` has a meaning.
        if headers.contains_key(PRAGMA) {
            return None;
        }
    } else {
        let value = HeaderValue::from_str(directives.as_str()).ok()?;
        view.headers_mut().insert(CACHE_CONTROL, value);
    }
    for name in [AGE, DATE, EXPIRES, VARY] {
        for value in headers.get_all(&name) {
            view.headers_mut().append(&name, own(value));
        }
    }
    Some(view)
}

fn varies_little(headers: &HeaderMap) -> bool {
    headers.get_all(VARY).iter().all(|value| {
        let mut names = value.as_bytes().split(|byte| *byte == b',');
        names.all(|name| name.trim_ascii().eq_ignore_ascii_case(b"accept-encoding"))
    })
}

fn is_too_large(headers: &HeaderMap) -> bool {
    let length = headers.get(CONTENT_LENGTH);
    let length = length.and_then(|value| value.to_str().ok()?.parse::<usize>().ok());
    length.is_some_and(|length| length > LARGEST_ANSWER)
}

fn copy(headers: &HeaderMap) -> HeaderMap {
    let mut copy = HeaderMap::with_capacity(headers.len());
    for (name, value) in headers {
        copy.append(name, own(value));
    }
    copy
}

/// Without this, the value would keep the whole buffer in memory that it was read into.
fn own(value: &HeaderValue) -> HeaderValue {
    HeaderValue::from_bytes(value.as_bytes()).unwrap_or_else(|_| value.clone())
}

fn size(headers: &HeaderMap) -> usize {
    let sizes = headers
        .iter()
        .map(|(name, value)| name.as_str().len() + value.len() + HEADER);
    sizes.sum()
}
