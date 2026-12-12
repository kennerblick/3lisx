use std::{
    error::Error,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use elisx_tls::{client_config, system_roots};
use hyper::{
    Request, Response, StatusCode, Uri, Version,
    body::Incoming,
    http::uri::{PathAndQuery, Scheme},
};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::{
    client::legacy::{self, connect::HttpConnector},
    rt::{TokioExecutor, TokioTimer},
};

use crate::{
    activity::{ActiveBody, Activity},
    handler::Refusal,
    headers::remove_hop_by_hop,
    limits::Limits,
};

const IDLE_CONNECTION: Duration = Duration::from_secs(30);

pub type Client = legacy::Client<HttpsConnector<HttpConnector>, ActiveBody<Incoming>>;

pub fn client(limits: &Limits) -> Result<Client, String> {
    let tls = client_config(system_roots()).map_err(|e| e.to_string())?;
    let mut tcp = HttpConnector::new();
    tcp.enforce_http(false);
    tcp.set_nodelay(true);
    tcp.set_connect_timeout(Some(limits.backend_connect));
    let connector = HttpsConnectorBuilder::new()
        .with_tls_config(tls)
        .https_or_http()
        .enable_http1()
        .wrap_connector(tcp);
    Ok(legacy::Client::builder(TokioExecutor::new())
        .pool_timer(TokioTimer::new())
        .pool_idle_timeout(IDLE_CONNECTION)
        .http1_max_buf_size(limits.header_bytes)
        .build(connector))
}

/// A group of equal servers, used in turn.
pub struct Upstream {
    name: String,
    servers: Vec<Uri>,
    next: AtomicUsize,
    client: Client,
    response_timeout: Duration,
}

impl Upstream {
    pub fn new(
        config: &elisx_config::Upstream,
        client: Client,
        limits: &Limits,
    ) -> Result<Arc<Self>, String> {
        let servers = config.servers.iter().map(|server| server.parse());
        Ok(Arc::new(Self {
            name: config.name.clone(),
            servers: servers
                .collect::<Result<_, _>>()
                .map_err(|e| format!("upstream {:?}: {e}", config.name))?,
            next: AtomicUsize::new(0),
            client,
            response_timeout: limits.backend_response,
        }))
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Expects headers that are already prepared for a backend.
    pub async fn forward(
        &self,
        request: Request<Incoming>,
        activity: Arc<Activity>,
    ) -> Result<Response<Incoming>, Refusal> {
        let mut request = request.map(|body| ActiveBody::new(body, activity.clone()));
        *request.uri_mut() = self.target(request.uri())?;
        *request.version_mut() = Version::HTTP_11;

        let mut response = tokio::select! {
            response = self.client.request(request) => response.map_err(|e| refusal(&e))?,
            () = activity.stalled(self.response_timeout) => {
                return Err(Refusal::new(StatusCode::GATEWAY_TIMEOUT, "backend did not respond"));
            }
        };
        if response.status().is_informational() {
            return Err(Refusal::new(
                StatusCode::BAD_GATEWAY,
                "backend switched protocols without being asked",
            ));
        }
        remove_hop_by_hop(response.headers_mut());
        *response.version_mut() = Version::HTTP_11;
        Ok(response)
    }

    fn target(&self, requested: &Uri) -> Result<Uri, Refusal> {
        let turn = self.next.fetch_add(1, Ordering::Relaxed);
        let server = &self.servers[turn % self.servers.len()];
        let mut parts = server.clone().into_parts();
        parts.scheme = parts.scheme.or(Some(Scheme::HTTP));
        parts.path_and_query = requested
            .path_and_query()
            .cloned()
            .or(Some(PathAndQuery::from_static("/")));
        Uri::from_parts(parts).map_err(|e| Refusal::bad_request(e.to_string()))
    }
}

fn refusal(error: &legacy::Error) -> Refusal {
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

fn with_causes(error: &dyn Error) -> String {
    let mut message = error.to_string();
    let mut cause = error.source();
    while let Some(inner) = cause {
        message = format!("{message}: {inner}");
        cause = inner.source();
    }
    message
}
