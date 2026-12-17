use std::{
    convert::Infallible,
    net::IpAddr,
    sync::{Arc, Mutex, PoisonError},
};

use http_body_util::{Either, Full, Limited};
use hyper::{
    Method, Request, Response, StatusCode,
    body::{Body as _, Bytes, Incoming},
    header::{CONNECTION, CONTENT_TYPE, HeaderValue, LOCATION, RETRY_AFTER, TRANSFER_ENCODING},
    http::uri::Authority,
    upgrade,
};

use crate::{
    activity::Activity,
    cache::{Lookup, Recorded},
    compression::{self, BackendBody},
    endpoint::Current,
    files::FileBody,
    headers::prepare_for_backend,
    listener::Listener,
    log::{LoggedBody, Record},
    routing::{Action, RoutePath, Site, requested_authority},
    websocket::{self, Tunnel},
};

pub type Body = Either<Full<Bytes>, Either<Recorded<BackendBody>, FileBody>>;

/// What is known about a request from its connection.
pub struct Origin {
    pub current: Current,
    pub client: IpAddr,
    /// The name the client asked for in the TLS handshake.
    pub server_name: Option<String>,
    pub activity: Arc<Activity>,
    /// Set when the connection switches to WebSocket.
    pub tunnel: Mutex<Option<Tunnel>>,
}

impl Origin {
    pub fn take_tunnel(&self) -> Option<Tunnel> {
        let mut tunnel = self.tunnel.lock().unwrap_or_else(PoisonError::into_inner);
        tunnel.take()
    }
}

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

    fn misdirected(reason: &str) -> Self {
        Self::new(StatusCode::MISDIRECTED_REQUEST, reason)
    }

    fn answer(self, record: &mut Record, is_head: bool) -> Response<Body> {
        record.error = Some(self.reason);
        error_page(self.status, is_head)
    }
}

pub async fn handle(
    origin: Arc<Origin>,
    request: Request<Incoming>,
) -> Result<Response<LoggedBody<Body>>, Infallible> {
    let activity = Activity::new(Some(origin.activity.clone()));
    let listener = origin.current.get();
    let mut record = Record::new(&request, origin.client, &listener);
    let is_head = request.method() == Method::HEAD;
    let is_chunked = request.headers().contains_key(TRANSFER_ENCODING);

    let mut response = match find_target(&origin, &listener, &request, &mut record) {
        Ok(Target::Challenge(answer)) => Response::new(Either::Left(answer.into())),
        Ok(Target::Site(site, authority)) => {
            let scheme = listener.scheme();
            let mut response = respond(
                &origin,
                site,
                authority,
                scheme,
                request,
                &activity,
                &mut record,
            )
            .await
            .unwrap_or_else(|refusal| refusal.answer(&mut record, is_head));
            site.headers.apply(response.headers_mut());
            response
        }
        Err(refusal) => refusal.answer(&mut record, is_head),
    };
    record.status = Some(response.status().as_u16());
    if is_chunked {
        // A proxy in front of 3lisx might see another end of this request, so
        // nothing that follows on the connection can be trusted.
        let close = HeaderValue::from_static("close");
        response.headers_mut().insert(CONNECTION, close);
    }
    Ok(response.map(|body| LoggedBody::new(body, activity, record)))
}

enum Target<'a> {
    /// For a certificate authority.
    Challenge(String),
    Site(&'a Site, Authority),
}

fn find_target<'a>(
    origin: &Origin,
    listener: &'a Listener,
    request: &Request<Incoming>,
    record: &mut Record,
) -> Result<Target<'a>, Refusal> {
    if matches!(*request.method(), Method::CONNECT | Method::TRACE) {
        return Err(Refusal::new(
            StatusCode::NOT_IMPLEMENTED,
            "method not supported",
        ));
    }
    let authority = requested_authority(request)
        .ok_or_else(|| Refusal::bad_request("missing or ambiguous host"))?;
    let host = authority.host().to_ascii_lowercase();
    record.host = Some(host.clone());

    if origin
        .server_name
        .as_ref()
        .is_some_and(|name| *name != host)
    {
        return Err(Refusal::misdirected("host differs from TLS server name"));
    }
    if let Some(answer) = listener.challenge_answer(request.uri().path()) {
        return Ok(Target::Challenge(answer));
    }
    let site = listener
        .sites
        .get(&host)
        .ok_or_else(|| Refusal::misdirected("unknown host"))?;
    record.site.clone_from(&site.name);
    Ok(Target::Site(site, authority))
}

async fn respond(
    origin: &Origin,
    site: &Site,
    authority: Authority,
    scheme: &'static str,
    mut request: Request<Incoming>,
    activity: &Arc<Activity>,
    record: &mut Record,
) -> Result<Response<Body>, Refusal> {
    if let Some(throttle) = &site.throttle
        && !throttle.admit(origin.client)
    {
        return Err(Refusal::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many requests from this client",
        ));
    }
    let path = RoutePath::parse(request.uri().path())
        .ok_or_else(|| Refusal::bad_request("ambiguous path"))?;
    let route = site
        .routes
        .find(&path)
        .ok_or_else(|| Refusal::new(StatusCode::NOT_FOUND, "no matching route"))?;
    match &route.action {
        Action::Redirect(target) => {
            redirect(target, &authority.host().to_ascii_lowercase(), &request)
        }
        Action::Serve(files) => files.respond(&request, &path).await,
        Action::Forward(upstream) => {
            record.upstream = Some(upstream.name().into());
            let cached = match &site.cache {
                Some(cache) => {
                    Lookup::new(&request, scheme, &authority).map(|l| (cache.clone(), l))
                }
                None => None,
            };
            if let Some((cache, lookup)) = &cached
                && let Some(answer) = cache.answer(lookup)
            {
                record.cache = Some("hit");
                return Ok(answer.map(|body| Either::Left(Full::new(body))));
            }
            if request.body().size_hint().lower() > site.max_body {
                return Err(Refusal::body_too_large());
            }
            let codings = match site.compress_backend && request.method() != Method::HEAD {
                true => compression::accepted(request.headers()),
                false => Vec::new(),
            };
            let client = websocket::is_requested(&request).then(|| upgrade::on(&mut request));
            let host = header_value(authority.as_str())?;
            prepare_for_backend(request.headers_mut(), &host, origin.client, scheme);
            if client.is_some() {
                websocket::announce(request.headers_mut());
            }
            // Not every client announces the size.
            let max_body = usize::try_from(site.max_body).unwrap_or(usize::MAX);
            let request = request.map(|body| Limited::new(body, max_body));
            let mut response = upstream.forward(request, activity.clone()).await?;
            if response.status() == StatusCode::SWITCHING_PROTOCOLS
                && let Some(client) = client
            {
                let backend = upgrade::on(&mut response);
                let mut tunnel = origin.tunnel.lock().unwrap_or_else(PoisonError::into_inner);
                *tunnel = Some(Tunnel { client, backend });
            }
            let response = compression::backend_answer(response, &codings);
            let response = match cached {
                Some((cache, lookup)) => {
                    record.cache = Some("miss");
                    lookup.record(cache, response)
                }
                None => response.map(Recorded::new),
            };
            Ok(response.map(|body| Either::Right(Either::Left(body))))
        }
    }
}

pub fn header_value(text: &str) -> Result<HeaderValue, Refusal> {
    HeaderValue::from_str(text).map_err(|e| Refusal::bad_request(e.to_string()))
}

/// Temporary, because browsers keep permanent redirects even after a mistake has
/// been corrected.
fn redirect<B>(target: &str, host: &str, request: &Request<B>) -> Result<Response<Body>, Refusal> {
    let uri = request
        .uri()
        .path_and_query()
        .map_or("/", |uri| uri.as_str());
    let location = target.replace("{host}", host).replace("{uri}", uri);
    let mut response = Response::new(Either::Left(Full::default()));
    *response.status_mut() = StatusCode::TEMPORARY_REDIRECT;
    response
        .headers_mut()
        .insert(LOCATION, header_value(&location)?);
    Ok(response)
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
