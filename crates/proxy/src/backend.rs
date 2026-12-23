mod body;
mod check;
mod client;
mod fastcgi;
#[cfg(fuzzing)]
pub use fastcgi::read_fuzzed;
mod servers;
mod slots;

use std::{error::Error, iter, net::IpAddr, sync::Arc, time::Duration};

use http_body_util::{Empty, LengthLimitError};
use hyper::{
    Request, Response, StatusCode, Uri, Version,
    body::{Body, Bytes, Incoming},
    header::UPGRADE,
    http::uri::{PathAndQuery, Scheme},
};
use hyper_util::client::legacy;
use tokio::task::JoinSet;

use self::{
    body::SharedBody,
    check::Check,
    client::Client,
    servers::{Address, Server, Servers},
    slots::Slots,
};
pub use self::{
    client::Clients,
    fastcgi::{ScriptBody, remove_ambiguous, request_head},
    slots::Slot,
};
use crate::{
    activity::{ActiveBody, Activity},
    answer::Refusal,
    headers::remove_hop_by_hop,
    limits::Limits,
    log::with_causes,
    pace::TooSlow,
    upload::Upload,
    websocket,
};

/// A group of equal servers, used in turn. Failed ones are skipped.
pub struct Upstream {
    name: String,
    servers: Servers,
    slots: Arc<Slots>,
    clients: Clients,
    connect_timeout: Duration,
    response_timeout: Duration,
    /// End when this is dropped.
    _checks: JoinSet<()>,
}

impl Upstream {
    pub fn new(
        config: &elisx_config::Upstream,
        clients: Clients,
        limits: &Limits,
    ) -> Result<Arc<Self>, String> {
        let in_upstream = |e: String| format!("upstream {:?}: {e}", config.name);
        let servers = Servers::new(config, limits.backend_pause).map_err(in_upstream)?;
        let mut checks = JoinSet::new();
        if let Some(settings) = &config.check {
            let check = Check::new(settings, limits.backend_check).map_err(in_upstream)?;
            for server in servers.iter() {
                checks.spawn(check.clone().repeat(server.clone(), clients.checks.clone()));
            }
        }
        Ok(Arc::new(Self {
            name: config.name.clone(),
            servers,
            slots: Slots::new(
                config.most_requests(),
                config.most_waiting(),
                limits.backend_wait,
            ),
            clients,
            connect_timeout: limits.backend_connect,
            response_timeout: limits.backend_response,
            _checks: checks,
        }))
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn servers(&self) -> impl Iterator<Item = &Server> {
        self.servers.iter().map(Arc::as_ref)
    }

    /// Waits until the servers have time for another request of this client. They are busy
    /// with it until the slot is dropped.
    pub async fn slot(&self, client: IpAddr) -> Result<Slot, Refusal> {
        self.slots.take(client).await
    }

    /// Expects headers that are already prepared for a backend.
    pub async fn forward(
        &self,
        request: Request<Upload>,
        activity: &Arc<Activity>,
    ) -> Result<Response<Incoming>, Refusal> {
        let request = request.map(|body| SharedBody::new(ActiveBody::new(body, activity.clone())));
        self.send(&self.clients.requests, request, activity).await
    }

    /// The same for a request of 3lisx itself, which has no body.
    pub async fn ask(
        &self,
        request: Request<Empty<Bytes>>,
        activity: &Arc<Activity>,
    ) -> Result<Response<Incoming>, Refusal> {
        self.send(&self.clients.checks, request, activity).await
    }

    /// Another server is only tried if there was no connection: otherwise the request may
    /// already have had an effect.
    async fn send<B>(
        &self,
        client: &Client<B>,
        request: Request<B>,
        activity: &Activity,
    ) -> Result<Response<Incoming>, Refusal>
    where
        B: Body<Data = Bytes, Error: Into<Box<dyn Error + Send + Sync>>>
            + Clone
            + Send
            + Unpin
            + 'static,
    {
        let (mut head, body) = request.into_parts();
        head.version = Version::HTTP_11;
        let may_switch = head.headers.contains_key(UPGRADE);

        let mut failure = Refusal::new(StatusCode::BAD_GATEWAY, "upstream has no HTTP servers");
        for server in self.servers.candidates() {
            let Address::Http(uri) = &server.address else {
                continue;
            };
            head.uri = address(uri, head.uri.path_and_query())
                .map_err(|e| Refusal::bad_request(e.to_string()))?;
            let request = Request::from_parts(head.clone(), body.clone());
            let result = tokio::select! {
                result = client.request(request) => result,
                () = activity.stalled(self.response_timeout) => {
                    return Err(Refusal::new(StatusCode::GATEWAY_TIMEOUT, "backend did not respond"));
                }
            };
            match result {
                Ok(response) => {
                    server.answered();
                    return prepare_for_client(response, may_switch);
                }
                Err(error) if error.is_connect() => {
                    server.unreachable(&with_causes(&error));
                    failure = refusal(&error);
                }
                Err(error) => return Err(refusal(&error)),
            }
        }
        Err(failure)
    }
}

/// The address of a path on a server.
fn address(server: &Uri, path: Option<&PathAndQuery>) -> Result<Uri, hyper::http::Error> {
    let mut parts = server.clone().into_parts();
    parts.scheme = parts.scheme.or(Some(Scheme::HTTP));
    parts.path_and_query = path.cloned().or(Some(PathAndQuery::from_static("/")));
    Ok(Uri::from_parts(parts)?)
}

fn prepare_for_client(
    mut response: Response<Incoming>,
    may_switch: bool,
) -> Result<Response<Incoming>, Refusal> {
    let switches = may_switch && websocket::is_accepted(&response);
    if response.status().is_informational() && !switches {
        return Err(Refusal::new(
            StatusCode::BAD_GATEWAY,
            "backend switched protocols without being asked",
        ));
    }
    remove_hop_by_hop(response.headers_mut());
    if switches {
        websocket::announce(response.headers_mut());
    }
    *response.version_mut() = Version::HTTP_11;
    Ok(response)
}

fn refusal(error: &legacy::Error) -> Refusal {
    for cause in iter::successors(error.source(), |cause| (*cause).source()) {
        if cause.is::<LengthLimitError>() {
            return Refusal::body_too_large();
        }
        if cause.is::<TooSlow>() {
            return Refusal::slow_upload();
        }
    }
    let request_is_broken = error
        .source()
        .and_then(|cause| cause.downcast_ref::<hyper::Error>())
        .is_some_and(hyper::Error::is_user);
    let status = if request_is_broken {
        StatusCode::BAD_REQUEST
    } else {
        StatusCode::BAD_GATEWAY
    };
    Refusal::new(status, with_causes(error))
}
