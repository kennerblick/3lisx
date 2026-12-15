use std::{
    fs::Metadata,
    ops::Range,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use httpdate::{fmt_http_date, parse_http_date};
use hyper::{
    HeaderMap,
    header::{HeaderName, IF_MODIFIED_SINCE, IF_NONE_MATCH, IF_RANGE, RANGE},
};

/// With what a client recognises whether its copy of a file is current.
pub struct Version {
    pub tag: String,
    /// In whole seconds, as in HTTP.
    modified: SystemTime,
}

impl Version {
    pub fn of(metadata: &Metadata) -> Self {
        let modified = metadata.modified().unwrap_or(UNIX_EPOCH);
        Self::new(modified, metadata.len(), SystemTime::now())
    }

    fn new(modified: SystemTime, size: u64, now: SystemTime) -> Self {
        let since_epoch = |time: SystemTime| time.duration_since(UNIX_EPOCH).unwrap_or_default();
        let modified = since_epoch(modified);
        Self {
            tag: format!("\"{:x}-{size:x}\"", modified.as_nanos()),
            modified: UNIX_EPOCH + Duration::from_secs(modified.min(since_epoch(now)).as_secs()),
        }
    }

    /// The same content in another coding has another tag.
    pub fn variant(self, coding: &str) -> Self {
        let tag = format!("{}-{coding}\"", self.tag.trim_end_matches('"'));
        Self { tag, ..self }
    }

    pub fn modified(&self) -> String {
        fmt_http_date(self.modified)
    }
}

/// Whether the client already has this version.
pub fn is_unmodified(headers: &HeaderMap, version: &Version) -> bool {
    if headers.contains_key(IF_NONE_MATCH) {
        return headers
            .get_all(IF_NONE_MATCH)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(','))
            .map(str::trim)
            .any(|tag| tag == "*" || tag.strip_prefix("W/").unwrap_or(tag) == version.tag);
    }
    text(headers, &IF_MODIFIED_SINCE)
        .and_then(|date| parse_http_date(date).ok())
        .is_some_and(|date| version.modified <= date)
}

#[derive(Debug, PartialEq)]
pub enum Selection {
    Everything,
    Part(Range<u64>),
    /// The requested part lies behind the end.
    Nothing,
}

/// Several ranges at once are answered with the whole file, which is allowed.
/// Assembling them has been used for attacks (CVE-2011-3192 in Apache).
pub fn select(headers: &HeaderMap, version: &Version, size: u64) -> Selection {
    let same_version = match headers.get(IF_RANGE) {
        None => true,
        Some(known) => known == version.tag.as_str() || known == version.modified().as_str(),
    };
    if !same_version {
        return Selection::Everything;
    }
    text(headers, &RANGE)
        .and_then(|range| part(range, size))
        .unwrap_or(Selection::Everything)
}

/// `None` if the range is not understood. It is ignored then.
fn part(range: &str, size: u64) -> Option<Selection> {
    let (first, last) = range.strip_prefix("bytes=")?.split_once('-')?;
    let part = match (first, last) {
        ("", length) => size.saturating_sub(number(length)?)..size,
        (first, "") => number(first)?..size,
        (first, last) => {
            let (first, last) = (number(first)?, number(last)?);
            if last < first {
                return None;
            }
            first..size.min(last.saturating_add(1))
        }
    };
    Some(if part.is_empty() {
        Selection::Nothing
    } else {
        Selection::Part(part)
    })
}

fn number(text: &str) -> Option<u64> {
    let is_number = text.bytes().all(|b| b.is_ascii_digit());
    is_number.then(|| text.parse().ok())?
}

/// The value of a header that occurs exactly once.
fn text<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    match (values.next(), values.next()) {
        (Some(value), None) => value.to_str().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    fn version() -> Version {
        Version::new(time(1_000_000_000), 10, time(2_000_000_000))
    }

    fn headers(fields: &[(HeaderName, &str)]) -> HeaderMap {
        let fields = fields.iter();
        fields
            .map(|(name, value)| (name.clone(), value.parse().unwrap()))
            .collect()
    }

    #[test]
    fn strange_modification_times_are_harmless() {
        let before_1970 = UNIX_EPOCH - Duration::from_secs(1);
        let now = time(5);
        for (modified, expected) in [(before_1970, time(0)), (time(u64::MAX >> 4), now)] {
            let version = Version::new(modified, 0, now);
            assert_eq!(version.modified(), fmt_http_date(expected));
        }
    }

    #[test]
    fn current_copies_are_recognised() {
        let version = version();
        let weak = format!("\"x\", W/{}", version.tag);
        let date = version.modified();
        let older = "Sat, 08 Sep 2001 00:00:00 GMT";
        for (fields, expected) in [
            (vec![], false),
            (vec![(IF_NONE_MATCH, version.tag.as_str())], true),
            (vec![(IF_NONE_MATCH, &weak)], true),
            (vec![(IF_NONE_MATCH, "*")], true),
            (vec![(IF_MODIFIED_SINCE, &date)], true),
            (vec![(IF_MODIFIED_SINCE, older)], false),
            (vec![(IF_MODIFIED_SINCE, "nonsense")], false),
            // The tag is more precise than the date.
            (
                vec![(IF_NONE_MATCH, "\"x\""), (IF_MODIFIED_SINCE, &date)],
                false,
            ),
        ] {
            let headers = headers(&fields);
            assert_eq!(is_unmodified(&headers, &version), expected, "{headers:?}");
        }
    }

    #[test]
    fn ranges() {
        let version = version();
        for (range, expected) in [
            ("bytes=0-0", Selection::Part(0..1)),
            ("bytes=2-5", Selection::Part(2..6)),
            ("bytes=2-", Selection::Part(2..10)),
            ("bytes=-3", Selection::Part(7..10)),
            ("bytes=-30", Selection::Part(0..10)),
            ("bytes=2-18446744073709551615", Selection::Part(2..10)),
            ("bytes=10-", Selection::Nothing),
            ("bytes=-0", Selection::Nothing),
            ("bytes=5-2", Selection::Everything),
            ("bytes=0-1,3-4", Selection::Everything),
            ("bytes=+1-2", Selection::Everything),
            ("bytes=--1", Selection::Everything),
            ("bytes=-", Selection::Everything),
            ("bytes=99999999999999999999-", Selection::Everything),
            ("lines=1-2", Selection::Everything),
        ] {
            let headers = headers(&[(RANGE, range)]);
            assert_eq!(select(&headers, &version, 10), expected, "{range}");
        }
    }

    #[test]
    fn range_of_another_version_is_ignored() {
        let version = version();
        for (known, expected) in [
            (version.tag.as_str(), Selection::Part(1..3)),
            (&version.modified(), Selection::Part(1..3)),
            ("\"old\"", Selection::Everything),
        ] {
            let headers = headers(&[(RANGE, "bytes=1-2"), (IF_RANGE, known)]);
            assert_eq!(select(&headers, &version, 10), expected, "{known}");
        }
    }
}
