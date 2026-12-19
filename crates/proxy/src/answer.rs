use http_body_util::{Either, Full};
use hyper::{
    Response, StatusCode,
    body::Bytes,
    header::{CONTENT_TYPE, HeaderValue, LOCATION, RETRY_AFTER},
};

use crate::{
    cache::Recorded, compression::BackendBody, files::FileBody, limits::Limit, log::Record,
    pace::TooSlow,
};

pub type Body = Either<Full<Bytes>, Either<Recorded<BackendBody>, FileBody>>;

/// A request that 3lisx answers with an error. The reason is only logged.
pub struct Refusal {
    status: StatusCode,
    reason: String,
    /// Where the client should go instead.
    location: Option<HeaderValue>,
    limit: Option<Limit>,
}

impl Refusal {
    pub fn new(status: StatusCode, reason: impl Into<String>) -> Self {
        Self {
            status,
            reason: reason.into(),
            location: None,
            limit: None,
        }
    }

    /// The client did too much.
    pub fn too_many(limit: Limit, reason: &str) -> Self {
        Self::new(StatusCode::TOO_MANY_REQUESTS, reason).because_of(limit)
    }

    /// All clients together did too much.
    pub fn busy(limit: Limit, reason: &str) -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, reason).because_of(limit)
    }

    pub fn slow_upload() -> Self {
        Self::new(StatusCode::REQUEST_TIMEOUT, TooSlow.to_string()).because_of(Limit::SlowUpload)
    }

    fn because_of(mut self, limit: Limit) -> Self {
        self.limit = Some(limit);
        self
    }

    /// The client asks for the other address with `GET`, whatever it sent here.
    pub fn see_other(location: HeaderValue, reason: &str) -> Self {
        Self {
            location: Some(location),
            ..Self::new(StatusCode::SEE_OTHER, reason)
        }
    }

    pub fn is_not_found(&self) -> bool {
        self.status == StatusCode::NOT_FOUND
    }

    /// Names the step that failed.
    pub fn during(mut self, step: &str) -> Self {
        self.reason = format!("{step}: {}", self.reason);
        self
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
        if let Some(limit) = self.limit {
            record.limited(limit);
        }
        record.error = Some(self.reason);
        let mut response = error_page(self.status, is_head);
        if let Some(location) = self.location {
            response.headers_mut().insert(LOCATION, location);
        }
        response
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
    if matches!(
        status,
        StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE
    ) {
        // Every limit allows at least one request per second.
        let seconds = HeaderValue::from_static("1");
        response.headers_mut().insert(RETRY_AFTER, seconds);
    }
    response
}

pub fn header_value(text: &str) -> Result<HeaderValue, Refusal> {
    HeaderValue::from_str(text).map_err(|e| Refusal::bad_request(e.to_string()))
}
