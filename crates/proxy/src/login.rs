use std::{sync::Arc, time::Duration};

use http_body_util::Empty;
use hyper::{
    HeaderMap, Request, Response, StatusCode,
    body::{Bytes, Incoming},
    header::{HeaderName, HeaderValue},
    http::uri::PathAndQuery,
};
use tokio::{sync::Semaphore, time::timeout};

use crate::{
    answer::{Refusal, header_value},
    backend::Upstream,
    handler::Visit,
    headers::{
        X_FORWARDED_METHOD, X_FORWARDED_URI, X_ORIGINAL_METHOD, X_ORIGINAL_URI, X_ORIGINAL_URL,
        prepare_for_backend,
    },
};

/// Asks a server such as Authelia whether a request may pass (ADR-0036). Without a clear
/// yes, it does not. Clients get nothing of what the server answers.
pub struct Login {
    upstream: Arc<Upstream>,
    path: PathAndQuery,
    timeout: Duration,
    headers: Vec<HeaderName>,
    redirect: Option<String>,
    /// So that a slow server does not collect requests without end.
    questions: Semaphore,
}

impl Login {
    pub fn new(
        config: &elisx_config::Login,
        upstream: Arc<Upstream>,
        questions: usize,
    ) -> Result<Self, String> {
        let headers = config.headers.iter().map(|name| name.parse());
        Ok(Self {
            upstream,
            path: config.path.parse().map_err(|e| format!("path: {e}"))?,
            timeout: Duration::from_secs(config.timeout_seconds),
            headers: headers
                .collect::<Result<_, _>>()
                .map_err(|e| format!("headers: {e}"))?,
            redirect: config.redirect.clone(),
            questions: Semaphore::new(questions),
        })
    }

    /// The headers that tell a backend who the client is.
    pub fn headers(&self) -> &[HeaderName] {
        &self.headers
    }

    /// Returns the headers for the backend if the request may pass.
    pub async fn ask<B>(
        &self,
        visit: &Visit<'_>,
        request: &Request<B>,
    ) -> Result<HeaderMap, Refusal> {
        let uri = request.uri().path_and_query();
        let uri = uri.map_or("/", PathAndQuery::as_str);
        let url = format!("{}://{}{uri}", visit.scheme, visit.authority);
        let question = self.question(visit, request, uri, &url)?;
        let answer = timeout(self.timeout, self.send(visit, question)).await;
        let answer = answer.unwrap_or_else(|_| Err(unavailable("did not answer in time")))?;
        match answer.status() {
            status if status.is_success() => Ok(self.identity(answer.headers())),
            StatusCode::FORBIDDEN => Err(Refusal::new(StatusCode::FORBIDDEN, "login: not allowed")),
            // Some servers answer with a redirect to their own page.
            status if status == StatusCode::UNAUTHORIZED || status.is_redirection() => {
                Err(self.login_page(&url)?)
            }
            status => Err(Refusal::new(
                StatusCode::BAD_GATEWAY,
                format!("login: unexpected answer {status}"),
            )),
        }
    }

    async fn send(
        &self,
        visit: &Visit<'_>,
        question: Request<Empty<Bytes>>,
    ) -> Result<Response<Incoming>, Refusal> {
        let permit = self.questions.acquire().await;
        let _permit = permit.map_err(|_| unavailable("is closed"))?;
        let answer = self.upstream.ask(question, visit.activity).await;
        answer.map_err(|refusal| refusal.during("login"))
    }

    /// Describes the request without its body. All its headers are included, because the
    /// server needs cookies and distinguishes browsers from programs. The address has the same
    /// bytes as the one that the backend gets.
    fn question<B>(
        &self,
        visit: &Visit<'_>,
        request: &Request<B>,
        uri: &str,
        url: &str,
    ) -> Result<Request<Empty<Bytes>>, Refusal> {
        let mut question = Request::new(Empty::new());
        *question.uri_mut() = self.path.clone().into();
        let headers = question.headers_mut();
        *headers = request.headers().clone();
        let host = header_value(visit.authority.as_str())?;
        prepare_for_backend(headers, &host, visit.origin.client, visit.scheme);
        let method = request.method().as_str();
        for (name, value) in [
            (X_FORWARDED_METHOD, method),
            (X_FORWARDED_URI, uri),
            (X_ORIGINAL_METHOD, method),
            (X_ORIGINAL_URI, uri),
            (X_ORIGINAL_URL, url),
        ] {
            headers.insert(name, header_value(value)?);
        }
        Ok(question)
    }

    fn identity(&self, answer: &HeaderMap) -> HeaderMap {
        let mut identity = HeaderMap::new();
        for name in &self.headers {
            for value in answer.get_all(name) {
                identity.append(name, value.clone());
            }
        }
        identity
    }

    fn login_page(&self, url: &str) -> Result<Refusal, Refusal> {
        const REASON: &str = "login: not logged in";
        let Some(target) = &self.redirect else {
            return Ok(Refusal::new(StatusCode::UNAUTHORIZED, REASON));
        };
        let target: HeaderValue = header_value(&target.replace("{url}", &percent_encoded(url)))?;
        Ok(Refusal::see_other(target, REASON))
    }
}

fn unavailable(problem: &str) -> Refusal {
    let reason = format!("login: the server {problem}");
    Refusal::new(StatusCode::SERVICE_UNAVAILABLE, reason)
}

/// As the value in a query.
fn percent_encoded(text: &str) -> String {
    let encode = |byte: u8| match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
            char::from(byte).to_string()
        }
        _ => format!("%{byte:02X}"),
    };
    text.bytes().map(encode).collect()
}
