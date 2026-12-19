mod stream;

use std::io::Result;

use http_body_util::Either;
use hyper::{
    HeaderMap, Response, StatusCode,
    body::Incoming,
    header::{
        ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, ETAG,
        HeaderValue, SET_COOKIE, VARY,
    },
};

pub use self::stream::CompressedBody;
use self::stream::Encoder;
use crate::{backend::ScriptBody, cache_control::Directives};

/// From a server or from a script.
pub type AnswerBody = Either<Incoming, ScriptBody>;

pub type BackendBody = Either<AnswerBody, CompressedBody>;

/// Smaller files gain too little.
pub const SMALLEST: u64 = 1024;
/// Larger files are compressed in memory only if a compressed copy lies next to them.
pub const LARGEST: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Coding {
    Brotli,
    Gzip,
}

impl Coding {
    /// The name in `Content-Encoding`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Brotli => "br",
            Self::Gzip => "gzip",
        }
    }

    /// The ending of a compressed copy next to the original.
    pub fn suffix(self) -> &'static str {
        match self {
            Self::Brotli => ".br",
            Self::Gzip => ".gz",
        }
    }

    pub fn compress(self, data: &[u8]) -> Result<Vec<u8>> {
        let mut encoder = Encoder::new(self);
        let mut output = encoder.write(data)?.to_vec();
        output.extend_from_slice(&encoder.finish()?);
        Ok(output)
    }
}

/// What the client accepts, the preferred first. Brotli wins a tie, because it is smaller.
pub fn accepted(headers: &HeaderMap) -> Vec<Coding> {
    let offers: Vec<(String, f32)> = headers
        .get_all(ACCEPT_ENCODING)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter_map(offer)
        .collect();
    let weight = |coding: Coding| {
        let named = offers.iter().find(|(name, _)| name == coding.name());
        let any = offers.iter().find(|(name, _)| name == "*");
        named.or(any).map_or(0.0, |(_, weight)| *weight)
    };
    let mut codings: Vec<(Coding, f32)> = [Coding::Brotli, Coding::Gzip]
        .into_iter()
        .map(|coding| (coding, weight(coding)))
        .filter(|(_, weight)| *weight > 0.0)
        .collect();
    codings.sort_by(|a, b| b.1.total_cmp(&a.1));
    codings.into_iter().map(|(coding, _)| coding).collect()
}

/// `gzip;q=0.5` as name and weight. A weight that is not understood counts as 0.
fn offer(text: &str) -> Option<(String, f32)> {
    let mut parts = text.split(';').map(str::trim);
    let name = parts
        .next()
        .filter(|name| !name.is_empty())?
        .to_ascii_lowercase();
    let weight = parts
        .find_map(|part| part.strip_prefix("q=").or_else(|| part.strip_prefix("Q=")))
        .map_or(Some(1.0), |weight| weight.parse::<f32>().ok())
        .filter(|weight| (0.0..=1.0).contains(weight))
        .unwrap_or(0.0);
    Some((name, weight))
}

/// Compresses the answer of a backend with the first of the codings, if it is worth it.
/// The codings are empty if the site does not want it.
pub fn backend_answer(
    mut response: Response<AnswerBody>,
    codings: &[Coding],
) -> Response<BackendBody> {
    let Some(&coding) = codings.first().filter(|_| is_worth_compressing(&response)) else {
        return response.map(Either::Left);
    };
    let headers = response.headers_mut();
    headers.remove(CONTENT_LENGTH);
    headers.insert(CONTENT_ENCODING, HeaderValue::from_static(coding.name()));
    headers.append(VARY, HeaderValue::from_static("accept-encoding"));
    // The same tag for other bytes would mislead caches.
    if let Some(tag) = headers.get(ETAG)
        && !tag.as_bytes().starts_with(b"W/")
        && let Ok(weak) = HeaderValue::from_bytes(&[b"W/", tag.as_bytes()].concat())
    {
        headers.insert(ETAG, weak);
    }
    response.map(|body| Either::Right(CompressedBody::new(body, coding)))
}

fn is_worth_compressing<B>(response: &Response<B>) -> bool {
    let headers = response.headers();
    let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
    let is_small = text(CONTENT_LENGTH)
        .and_then(|length| length.parse::<u64>().ok())
        .is_some_and(|length| length < SMALLEST);
    response.status() == StatusCode::OK
        && !headers.contains_key(CONTENT_ENCODING)
        && !headers.contains_key(CONTENT_RANGE)
        && text(CONTENT_TYPE).is_some_and(is_worth_it)
        && !is_small
        && !is_forbidden(headers)
}

/// The size of a compressed answer can reveal its secrets (BREACH), and answers for one
/// visitor are the ones that contain some.
fn is_forbidden(headers: &HeaderMap) -> bool {
    let reasons = ["no-transform", "private", "no-store"];
    headers.contains_key(SET_COOKIE)
        || Directives::of(headers).is_none_or(|directives| directives.contain(&reasons))
}

/// Text gets much smaller, pictures and archives are compressed already. Events are sent
/// one by one, so they stay as they are.
pub fn is_worth_it(content_type: &str) -> bool {
    let kind = content_type.split(';').next().unwrap_or_default().trim();
    kind != "text/event-stream" && kind.starts_with("text/")
        || kind.ends_with("+json")
        || kind.ends_with("+xml")
        || matches!(
            kind,
            "application/javascript" | "application/json" | "application/xml" | "image/svg+xml"
        )
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use hyper::header::HeaderValue;

    use super::*;

    fn accepted_for(value: &str) -> Vec<Coding> {
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT_ENCODING, HeaderValue::from_str(value).unwrap());
        accepted(&headers)
    }

    #[test]
    fn the_preference_of_the_client_counts() {
        use Coding::{Brotli, Gzip};
        for (value, expected) in [
            ("gzip, deflate, br, zstd", &[Brotli, Gzip][..]),
            ("gzip", &[Gzip]),
            ("br;q=0.5, gzip", &[Gzip, Brotli]),
            ("GZIP;Q=0.8", &[Gzip]),
            ("*", &[Brotli, Gzip]),
            ("*;q=0.1, br;q=0", &[Gzip]),
            ("gzip;q=0, br;q=x", &[]),
            ("identity", &[]),
            ("", &[]),
        ] {
            assert_eq!(accepted_for(value), expected, "{value}");
        }
        assert!(accepted(&HeaderMap::new()).is_empty());
    }

    #[test]
    fn compressed_text_can_be_restored() {
        let text = "a line of text that repeats\n".repeat(100);
        let brotli = Coding::Brotli.compress(text.as_bytes()).unwrap();
        let gzip = Coding::Gzip.compress(text.as_bytes()).unwrap();
        assert!(brotli.len() < text.len() / 10 && gzip.len() < text.len() / 10);

        let mut restored = String::new();
        brotli::Decompressor::new(&brotli[..], 4096)
            .read_to_string(&mut restored)
            .unwrap();
        assert_eq!(restored, text);
        restored.clear();
        flate2::read::GzDecoder::new(&gzip[..])
            .read_to_string(&mut restored)
            .unwrap();
        assert_eq!(restored, text);
    }

    #[test]
    fn only_text_is_worth_it() {
        for kind in [
            "text/html; charset=utf-8",
            "text/css",
            "application/javascript",
            "application/json",
            "application/manifest+json",
            "image/svg+xml",
        ] {
            assert!(is_worth_it(kind), "{kind}");
        }
        for kind in [
            "image/png",
            "application/octet-stream",
            "application/zip",
            "font/woff2",
            "text/event-stream",
        ] {
            assert!(!is_worth_it(kind), "{kind}");
        }
    }
}
