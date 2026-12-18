use std::time::Duration;

use elisx_tls::{client_config, system_roots};
use http_body_util::{Empty, Limited};
use hyper::body::{Body, Bytes, Incoming};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::{
    client::legacy::{self, connect::HttpConnector},
    rt::{TokioExecutor, TokioTimer},
};

use super::body::SharedBody;
use crate::{activity::ActiveBody, limits::Limits};

const IDLE_CONNECTION: Duration = Duration::from_secs(30);

type Connector = HttpsConnector<HttpConnector>;
pub type Client<B> = legacy::Client<Connector, B>;
pub type RequestClient = Client<SharedBody<ActiveBody<Limited<Incoming>>>>;
/// For requests of 3lisx itself.
pub type CheckClient = Client<Empty<Bytes>>;

/// Connections to backends, shared by all upstreams.
#[derive(Clone)]
pub struct Clients {
    pub requests: RequestClient,
    pub checks: CheckClient,
}

impl Clients {
    pub fn new(limits: &Limits) -> Result<Self, String> {
        let connector = connector(limits)?;
        Ok(Self {
            requests: client(connector.clone(), limits),
            checks: client(connector, limits),
        })
    }
}

fn connector(limits: &Limits) -> Result<Connector, String> {
    let tls = client_config(system_roots()).map_err(|e| e.to_string())?;
    let mut tcp = HttpConnector::new();
    tcp.enforce_http(false);
    tcp.set_nodelay(true);
    tcp.set_connect_timeout(Some(limits.backend_connect));
    Ok(HttpsConnectorBuilder::new()
        .with_tls_config(tls)
        .https_or_http()
        .enable_http1()
        .wrap_connector(tcp))
}

fn client<B>(connector: Connector, limits: &Limits) -> legacy::Client<Connector, B>
where
    B: Body + Send,
    B::Data: Send,
{
    legacy::Client::builder(TokioExecutor::new())
        .pool_timer(TokioTimer::new())
        .pool_idle_timeout(IDLE_CONNECTION)
        .http1_max_buf_size(limits.header_bytes)
        .build(connector)
}
