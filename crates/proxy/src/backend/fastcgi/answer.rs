use std::{
    future::poll_fn,
    pin::Pin,
    task::{Context, Poll, ready},
};

use http_body_util::LengthLimitError;
use httparse::{EMPTY_HEADER, Status, parse_headers};
use hyper::{
    HeaderMap, Response, StatusCode,
    body::{Body, Bytes, Frame},
    header::{CONTENT_LENGTH, HeaderName, HeaderValue, LOCATION},
};

use super::exchange::{Cause, Exchange, Failure};
use crate::{answer::Refusal, headers::remove_hop_by_hop, pace::TooSlow};

const LARGEST_HEAD: usize = 64 * 1024;
const MOST_HEADERS: usize = 100;
const STATUS: HeaderName = HeaderName::from_static("status");
/// Orders for NGINX, which clients should not see.
const FOR_NGINX: &str = "x-accel-";

/// Waits for the headers of a script.
pub async fn read_answer(
    mut exchange: Exchange,
    has_body: bool,
) -> Result<Response<ScriptBody>, Refusal> {
    let mut output = Vec::new();
    loop {
        let part = poll_fn(|context| exchange.poll_output(context)).await;
        let Some(part) = part.map_err(refusal)? else {
            return Err(bad_answer("script ended before its headers were complete"));
        };
        // Only look at the new part, so that many small ones do not take long.
        let new = output.len().saturating_sub(3);
        output.extend_from_slice(&part);
        if has_empty_line(&output[new..])
            && let Some((length, mut headers)) = headers(&output)?
        {
            let status = take_status(&mut headers)?;
            let remaining = content_length(&headers)?;
            let is_empty = matches!(status, StatusCode::NO_CONTENT | StatusCode::NOT_MODIFIED);
            let body = match has_body && !is_empty {
                true => ScriptBody::new(exchange, output.split_off(length).into(), remaining),
                false => ScriptBody::empty(),
            };
            let mut response = Response::new(body);
            *response.status_mut() = status;
            *response.headers_mut() = headers;
            return Ok(response);
        }
        if output.len() > LARGEST_HEAD {
            return Err(bad_answer("headers of the script are too large"));
        }
    }
}

fn has_empty_line(text: &[u8]) -> bool {
    text.windows(2).any(|end| end == b"\n\n") || text.windows(3).any(|end| end == b"\n\r\n")
}

/// The headers and their length. `None` if they are not complete.
fn headers(output: &[u8]) -> Result<Option<(usize, HeaderMap)>, Refusal> {
    let mut space = [EMPTY_HEADER; MOST_HEADERS];
    let invalid = |problem: &dyn ToString| {
        bad_answer(&format!(
            "invalid header of the script: {}",
            problem.to_string()
        ))
    };
    let parsed = parse_headers(output, &mut space).map_err(|e| invalid(&e))?;
    let Status::Complete((length, found)) = parsed else {
        return Ok(None);
    };
    if length > LARGEST_HEAD {
        return Err(bad_answer("headers of the script are too large"));
    }
    let mut headers = HeaderMap::new();
    for header in found {
        let name = HeaderName::from_bytes(header.name.as_bytes()).map_err(|e| invalid(&e))?;
        let value = HeaderValue::from_bytes(header.value).map_err(|e| invalid(&e))?;
        if !name.as_str().starts_with(FOR_NGINX) {
            headers.append(name, value);
        }
    }
    remove_hop_by_hop(&mut headers);
    Ok(Some((length, headers)))
}

/// Reads an answer of a backend that can contain anything, as far as 3lisx would.
#[cfg(fuzzing)]
pub fn read_fuzzed(answer: &[u8]) {
    use std::task::{Context, Poll, Waker};

    use super::record::{Record, Records};

    let mut records = Records::new(answer);
    let mut context = Context::from_waker(Waker::noop());
    let mut output = Vec::new();
    while let Poll::Ready(Ok(record)) = records.poll_next(&mut context) {
        match record {
            Record::Output(data) => output.extend(data),
            Record::Errors(_) => {}
            Record::End => break,
        }
    }
    if let Ok(Some((length, mut headers))) = headers(&output) {
        assert!(length <= output.len());
        let _ = take_status(&mut headers);
        let _ = content_length(&headers);
    }
}

/// `Status: 404 Not Found` is the way of CGI to name the status.
fn take_status(headers: &mut HeaderMap) -> Result<StatusCode, Refusal> {
    let mut values = headers.get_all(STATUS).iter();
    let status = match (values.next(), values.next()) {
        (None, _) if headers.contains_key(LOCATION) => Some(StatusCode::FOUND),
        (None, _) => Some(StatusCode::OK),
        (Some(value), None) => {
            let code = value.as_bytes().split(|b| *b == b' ').next();
            code.and_then(|code| StatusCode::from_bytes(code).ok())
                .filter(|status| (200..600).contains(&status.as_u16()))
        }
        (Some(_), Some(_)) => None,
    };
    headers.remove(STATUS);
    status.ok_or_else(|| bad_answer("invalid status of the script"))
}

fn content_length(headers: &HeaderMap) -> Result<Option<u64>, Refusal> {
    let mut values = headers.get_all(CONTENT_LENGTH).iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    let is_number = value.as_bytes().iter().all(u8::is_ascii_digit);
    let length = value.to_str().ok().filter(|_| is_number);
    match length.and_then(|length| length.parse().ok()) {
        Some(length) if values.next().is_none() => Ok(Some(length)),
        _ => Err(bad_answer("invalid length of the answer")),
    }
}

fn refusal(failure: Failure) -> Refusal {
    match failure {
        Failure::Upload(cause) if cause.is::<LengthLimitError>() => Refusal::body_too_large(),
        Failure::Upload(cause) if cause.is::<TooSlow>() => Refusal::slow_upload(),
        Failure::Upload(_) => Refusal::bad_request(failure.to_string()),
        Failure::Backend(_) => bad_answer(&failure.to_string()),
    }
}

fn bad_answer(reason: &str) -> Refusal {
    Refusal::new(StatusCode::BAD_GATEWAY, reason)
}

/// The output of a script after its headers.
pub struct ScriptBody {
    /// `None` at the end.
    exchange: Option<Exchange>,
    /// Arrived together with the headers.
    first: Bytes,
    /// Of the length that the script has announced.
    remaining: Option<u64>,
}

impl ScriptBody {
    fn new(exchange: Exchange, first: Bytes, remaining: Option<u64>) -> Self {
        let mut body = Self {
            exchange: Some(exchange),
            first: Bytes::new(),
            remaining,
        };
        body.first = body.count(first);
        body
    }

    fn empty() -> Self {
        Self {
            exchange: None,
            first: Bytes::new(),
            remaining: None,
        }
    }

    /// Cuts off what exceeds the announced length, and ends when it is reached.
    fn count(&mut self, mut data: Bytes) -> Bytes {
        if let Some(remaining) = &mut self.remaining {
            data.truncate(usize::try_from(*remaining).unwrap_or(usize::MAX));
            *remaining -= u64::try_from(data.len()).unwrap_or(*remaining);
            if *remaining == 0 {
                self.exchange = None;
            }
        }
        data
    }
}

impl Body for ScriptBody {
    type Data = Bytes;
    type Error = Cause;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Cause>>> {
        if !self.first.is_empty() {
            let first = std::mem::take(&mut self.first);
            return Poll::Ready(Some(Ok(Frame::data(first))));
        }
        let Some(exchange) = &mut self.exchange else {
            return Poll::Ready(None);
        };
        Poll::Ready(match ready!(exchange.poll_output(context)) {
            Ok(Some(data)) => Some(Ok(Frame::data(self.count(data)))),
            Ok(None) => {
                self.exchange = None;
                let is_short = self.remaining.is_some();
                is_short.then(|| Err("script sent less than it announced".into()))
            }
            Err(failure) => Some(Err(failure.into())),
        })
    }

    fn is_end_stream(&self) -> bool {
        self.exchange.is_none() && self.first.is_empty()
    }
}
