use std::{pin::Pin, time::Duration};

use bytes::Bytes;
use elisx_tls::{client_config, system_roots};
use http::Request;
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use instant_acme::{BodyWrapper, BytesResponse, Error, HttpClient};
use tokio::time::timeout;

const PATIENCE: Duration = Duration::from_secs(30);

/// Connects to the authority under the TLS policy of 3lisx.
pub struct HttpsClient(Client<HttpsConnector<HttpConnector>, BodyWrapper<Bytes>>);

impl HttpsClient {
    pub fn new() -> Result<Self, String> {
        let tls = client_config(system_roots()).map_err(|e| e.to_string())?;
        let connector = HttpsConnectorBuilder::new()
            .with_tls_config(tls)
            .https_only()
            .enable_http1()
            .build();
        Ok(Self(Client::builder(TokioExecutor::new()).build(connector)))
    }
}

impl HttpClient for HttpsClient {
    fn request(
        &self,
        request: Request<BodyWrapper<Bytes>>,
    ) -> Pin<Box<dyn Future<Output = Result<BytesResponse, Error>> + Send>> {
        let response = self.0.request(request);
        Box::pin(async move {
            match timeout(PATIENCE, response).await {
                Ok(Ok(response)) => Ok(response.into()),
                Ok(Err(e)) => Err(Error::Other(Box::new(e))),
                Err(_) => Err(Error::Other("the authority did not respond".into())),
            }
        })
    }
}
