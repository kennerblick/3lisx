use http_body_util::{Either, Full};
use hyper::{
    Response, StatusCode,
    body::Bytes,
    header::{CONTENT_TYPE, HeaderValue, RETRY_AFTER},
};

use crate::{cache::Recorded, compression::BackendBody, files::FileBody, log::Record};

pub type Body = Either<Full<Bytes>, Either<Recorded<BackendBody>, FileBody>>;

/// A request that 3lisx answers with an error. The reason is only logged.
pub struct Refusal {
    status: StatusCode,
    reason: String,
}

impl Refusal {
    pub fn new(status: StatusCode, reason: impl Into<String>) -> Self {
        Self {
            status,
            reason: reason.into(),
        }
    }

    pub fn bad_request(reason: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, reason)
    }

    pub fn body_too_large() -> Self {
        Self::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "body is larger than max_body_mib allows",
        )
    }

    pub fn misdirected(reason: &str) -> Self {
        Self::new(StatusCode::MISDIRECTED_REQUEST, reason)
    }

    pub fn answer(self, record: &mut Record, is_head: bool) -> Response<Body> {
        record.error = Some(self.reason);
        error_page(self.status, is_head)
    }
}

pub fn error_page(status: StatusCode, is_head: bool) -> Response<Body> {
    let text = if is_head {
        String::new()
    } else {
        format!("{status}\n")
    };
    let mut response = Response::new(Either::Left(Full::from(text)));
    *response.status_mut() = status;
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    if status == StatusCode::TOO_MANY_REQUESTS {
        // Every limit allows at least one request per second.
        let seconds = HeaderValue::from_static("1");
        response.headers_mut().insert(RETRY_AFTER, seconds);
    }
    response
}

pub fn header_value(text: &str) -> Result<HeaderValue, Refusal> {
    HeaderValue::from_str(text).map_err(|e| Refusal::bad_request(e.to_string()))
}
