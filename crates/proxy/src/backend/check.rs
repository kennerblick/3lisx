use std::{sync::Arc, time::Duration};

use http_body_util::{BodyExt, Empty, Limited};
use hyper::{
    Request,
    header::{CONNECTION, HeaderValue},
    http::uri::PathAndQuery,
};
use tokio::time::{sleep, timeout};

use super::{
    address,
    client::CheckClient,
    servers::{Address, Server},
};
use crate::log::with_causes;

/// Of the body of an answer, whose content does not matter.
const MOST_READ: usize = 64 * 1024;

/// Asks a server regularly whether it is able to work.
#[derive(Clone)]
pub struct Check {
    path: PathAndQuery,
    status: u16,
    interval: Duration,
    timeout: Duration,
}

impl Check {
    pub fn new(config: &elisx_config::Check, timeout: Duration) -> Result<Self, String> {
        Ok(Self {
            path: config.path.parse().map_err(|e| format!("check: {e}"))?,
            status: config.status,
            interval: Duration::from_secs(config.interval_seconds),
            timeout,
        })
    }

    pub async fn repeat(self, server: Arc<Server>, client: CheckClient) {
        loop {
            server.checked(self.ask(&server, &client).await);
            sleep(self.interval).await;
        }
    }

    async fn ask(&self, server: &Server, client: &CheckClient) -> Result<(), String> {
        let Address::Http(uri) = &server.address else {
            return Err("check: only possible over HTTP".into());
        };
        let uri = address(uri, Some(&self.path)).map_err(|e| e.to_string())?;
        let mut request = Request::new(Empty::new());
        *request.uri_mut() = uri;
        // Shows that the server still accepts connections, and none is closed by it just now.
        let close = HeaderValue::from_static("close");
        request.headers_mut().insert(CONNECTION, close);
        let response = timeout(self.timeout, client.request(request))
            .await
            .map_err(|_| "check: no answer in time".to_owned())?
            .map_err(|e| format!("check: {}", with_causes(&e)))?;
        let status = response.status().as_u16();
        // Closing without reading would look like a failure to the server.
        let body = Limited::new(response.into_body(), MOST_READ).collect();
        let _ = timeout(self.timeout, body).await;
        if status == self.status {
            Ok(())
        } else {
            Err(format!("check: status {status} instead of {}", self.status))
        }
    }
}
