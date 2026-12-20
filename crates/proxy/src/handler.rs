use std::{
    convert::Infallible,
    net::IpAddr,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use http_body_util::{Either, Full};
use hyper::{
    Method, Request, Response, StatusCode,
    body::Incoming,
    header::{CONNECTION, HeaderValue, LOCATION, TRANSFER_ENCODING},
    http::uri::Authority,
};
use tokio::time::{Instant, sleep_until};

use crate::{
    activity::Activity,
    answer::{Body, Refusal, header_value},
    cache_control::make_private,
    clients::{Admission, TooMany},
    delivery::{DeliveredBody, Deliveries},
    endpoint::Current,
    forward::forward,
    gate::Gate,
    headers::remove_forged,
    limits::Limit,
    listener::Listener,
    log::{Record, Tls},
    routing::{Action, Route, RoutePath, Site, Terms, requested_authority, with_real_port},
    throttle::Throttle,
    websocket::{self, Tunnel},
};

/// The log for programs such as fail2ban contains requests with this reason.
pub const TOO_MANY_REQUESTS: &str = "too many requests from this client";

/// What is known about a request from its connection.
pub struct Origin {
    pub current: Current,
    pub gate: Arc<Gate>,
    pub client: IpAddr,
    /// The port that the client has reached on this machine.
    pub port: u16,
    /// The name the client asked for in the TLS handshake.
    pub server_name: Option<String>,
    pub tls: Option<Tls>,
    pub activity: Arc<Activity>,
    pub deliveries: Deliveries<Body>,
    /// Set when the connection switches to WebSocket.
    pub tunnel: Mutex<Option<Tunnel>>,
    /// Where that was allowed.
    pub place: Mutex<Option<Place>>,
}

/// The route that allowed a WebSocket connection.
pub struct Place {
    host: String,
    path: RoutePath,
    terms: Terms,
}

impl Place {
    pub fn still_exists(&self, listener: &Listener) -> bool {
        let site = listener.sites.get(&self.host);
        let route = site.and_then(|site| site.routes.find(&self.path));
        route.is_some_and(|route| route.terms == self.terms)
    }
}

impl Origin {
    pub fn take_tunnel(&self) -> Option<(Tunnel, Place)> {
        let mut tunnel = self.tunnel.lock().unwrap_or_else(PoisonError::into_inner);
        let mut place = self.place.lock().unwrap_or_else(PoisonError::into_inner);
        Some((tunnel.take()?, place.take()?))
    }

    /// Completes once there has been no progress for `limit`, unless an answer may take longer.
    pub async fn idle(&self, limit: Duration) {
        loop {
            self.activity.stalled(limit).await;
            let now = Instant::now();
            match self.deliveries.patient_until() {
                Some(until) if until > now => sleep_until(until.min(now + limit)).await,
                _ => return,
            }
        }
    }

    fn set_place(&self, place: Place) {
        *self.place.lock().unwrap_or_else(PoisonError::into_inner) = Some(place);
    }
}

/// A request to a site, without the request itself.
pub struct Visit<'a> {
    pub origin: &'a Origin,
    pub site: &'a Site,
    pub authority: Authority,
    pub scheme: &'static str,
    pub activity: &'a Arc<Activity>,
}

pub async fn handle(
    origin: Arc<Origin>,
    request: Request<Incoming>,
) -> Result<Response<DeliveredBody<Body>>, Infallible> {
    let activity = Activity::new(Some(origin.activity.clone()));
    let listener = origin.current.get();
    let mut record = Record::new(&request, &origin, &listener);
    let is_head = request.method() == Method::HEAD;
    let is_chunked = request.headers().contains_key(TRANSFER_ENCODING);

    let mut response = match find_target(&origin, &listener, &request, &mut record) {
        Ok(Target::Challenge(answer)) => Response::new(Either::Left(answer.into())),
        Ok(Target::Site(site, authority)) => {
            let visit = Visit {
                origin: &origin,
                site,
                authority,
                scheme: listener.scheme(),
                activity: &activity,
            };
            let mut response = respond(&visit, request, &mut record)
                .await
                .unwrap_or_else(|refusal| refusal.answer(&mut record, is_head));
            site.headers.apply(response.headers_mut());
            if record.is_personal {
                make_private(response.headers_mut());
            }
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
    Ok(response.map(|body| origin.deliveries.start(body, activity, record)))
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
    record.log_query = site.log_query;
    let authority = with_real_port(authority, listener.scheme(), origin.port).ok_or_else(|| {
        Refusal::misdirected("the port in the host is not the one of the listener")
    })?;
    Ok(Target::Site(site, authority))
}

async fn respond(
    visit: &Visit<'_>,
    mut request: Request<Incoming>,
    record: &mut Record,
) -> Result<Response<Body>, Refusal> {
    remove_forged(request.headers_mut(), &visit.site.identity);
    check_rate(visit.site.throttle.as_ref(), visit.origin.client)?;
    record.admission = Some(admit(visit.origin)?);
    let path = RoutePath::parse(request.uri().path())
        .ok_or_else(|| Refusal::bad_request("ambiguous path"))?;
    let (route, path) = find_route(visit.site, path).await?;
    check_rate(route.throttle.as_ref(), visit.origin.client)?;
    record.min_rate = route.min_rate;
    record.idle = route.idle;
    record.is_personal = route.login.is_some();
    if visit.site.routes.evades_login(&path, route) {
        return Err(Refusal::bad_request(
            "backends could read the path as one that needs a login",
        ));
    }
    if matches!(route.action, Action::Forward(_) | Action::Run(_)) && !path.is_unambiguous() {
        return Err(Refusal::bad_request(
            "backends could read the path differently",
        ));
    }
    if websocket::is_requested(&request) {
        visit.origin.set_place(Place {
            host: visit.authority.host().to_ascii_lowercase(),
            path: path.clone(),
            terms: route.terms.clone(),
        });
    }
    let identity = match &route.login {
        Some(login) => Some(login.ask(visit, &request).await?),
        None => None,
    };
    let response = match &route.action {
        Action::Redirect(target) => redirect(target, &visit.authority, &request)?,
        Action::Serve(files) => files.respond(&request, &path).await?,
        Action::Forward(upstream) => {
            forward(visit, upstream, None, request, identity.as_ref(), record).await?
        }
        Action::Run(scripts) => {
            let script = scripts.find(&path).await?;
            let upstream = &scripts.upstream;
            let identity = identity.as_ref();
            forward(visit, upstream, Some(script), request, identity, record).await?
        }
    };
    Ok(response)
}

fn check_rate(throttle: Option<&Throttle>, client: IpAddr) -> Result<(), Refusal> {
    match throttle {
        Some(throttle) if !throttle.admit(client) => {
            Err(Refusal::too_many(Limit::RequestRate, TOO_MANY_REQUESTS))
        }
        _ => Ok(()),
    }
}

/// Counts the request until its answer is delivered.
fn admit(origin: &Origin) -> Result<Admission, Refusal> {
    let admission = origin.gate.requests.admit(origin.client);
    admission.map_err(|too_many| match too_many {
        TooMany::OfClient(_) => Refusal::too_many(
            Limit::RequestsOfClient,
            "too many requests at a time, see requests_per_client",
        ),
        TooMany::OfAll => Refusal::busy(
            Limit::Requests,
            "too many requests of all clients at a time, see requests",
        ),
    })
}

/// The route for a path. For a directory whose start page is a program, it is the route for
/// this program, together with its path.
async fn find_route(site: &Site, path: RoutePath) -> Result<(&Route, RoutePath), Refusal> {
    let not_found = |reason: &str| Refusal::new(StatusCode::NOT_FOUND, reason);
    let find = |path: &RoutePath| {
        let route = site.routes.find(path);
        route.ok_or_else(|| not_found("no matching route"))
    };
    let route = find(&path)?;
    let Action::Serve(files) = &route.action else {
        return Ok((route, path));
    };
    let Some(name) = files.program_for(&path).await? else {
        return Ok((route, path));
    };
    let path = path.with_file(&name);
    let program = find(&path)?;
    let login = |route: &Route| route.login.as_ref().map(Arc::as_ptr);
    match program.action {
        Action::Run(_) if login(program) == login(route) => Ok((program, path)),
        _ => Err(not_found(
            "the start page is a program without a suitable route",
        )),
    }
}

/// Temporary, because browsers keep permanent redirects even after a mistake has
/// been corrected.
fn redirect<B>(
    target: &str,
    authority: &Authority,
    request: &Request<B>,
) -> Result<Response<Body>, Refusal> {
    let host = authority.host().to_ascii_lowercase();
    let uri = request
        .uri()
        .path_and_query()
        .map_or("/", |uri| uri.as_str());
    let location = target.replace("{host}", &host).replace("{uri}", uri);
    let mut response = Response::new(Either::Left(Full::default()));
    *response.status_mut() = StatusCode::TEMPORARY_REDIRECT;
    response
        .headers_mut()
        .insert(LOCATION, header_value(&location)?);
    Ok(response)
}
