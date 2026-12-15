use std::io::{Result, Write};

use flate2::{Compression, write::GzEncoder};
use hyper::{HeaderMap, header::ACCEPT_ENCODING};

/// Smaller files gain too little.
pub const SMALLEST: u64 = 1024;
/// Larger files are compressed in memory only if a compressed copy lies next to them.
pub const LARGEST: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
        match self {
            Self::Brotli => {
                // Quality 5 of 11: most of the gain, little of the time.
                let mut writer = brotli::CompressorWriter::new(Vec::new(), 4096, 5, 22);
                writer.write_all(data)?;
                Ok(writer.into_inner())
            }
            Self::Gzip => {
                let mut writer = GzEncoder::new(Vec::new(), Compression::default());
                writer.write_all(data)?;
                writer.finish()
            }
        }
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

/// Text gets much smaller, pictures and archives are compressed already.
pub fn is_worth_it(content_type: &str) -> bool {
    let kind = content_type.split(';').next().unwrap_or_default();
    kind.starts_with("text/")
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
        ] {
            assert!(!is_worth_it(kind), "{kind}");
        }
    }
}
