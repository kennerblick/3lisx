use std::{pin::Pin, time::Duration};

use bytes::Bytes;
use elisx_tls::{client_config, system_roots};
use http::{Request, Response};
use http_body_util::{BodyExt, Full, Limited};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use instant_acme::{BodyWrapper, BytesResponse, Error, HttpClient};
use tokio::time::timeout;

const PATIENCE: Duration = Duration::from_secs(30);
const LARGEST_ANSWER: usize = 1024 * 1024;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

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
            let answer = async { read(response.await?).await };
            match timeout(PATIENCE, answer).await {
                Ok(Ok(answer)) => Ok(answer.into()),
                Ok(Err(e)) => Err(Error::Other(e)),
                Err(_) => Err(Error::Other("the authority did not respond".into())),
            }
        })
    }
}

/// The library reads answers without any limit, so they are read here.
async fn read<B>(response: Response<B>) -> Result<Response<Full<Bytes>>, BoxError>
where
    B: BodyExt,
    B::Error: Into<BoxError>,
{
    let (head, body) = response.into_parts();
    let body = Limited::new(body, LARGEST_ANSWER).collect().await?;
    Ok(Response::from_parts(head, Full::new(body.to_bytes())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn oversized_answers_are_refused() {
        let answer = |size| read(Response::new(Full::new(Bytes::from(vec![0; size]))));
        assert!(answer(LARGEST_ANSWER).await.is_ok());
        assert!(answer(LARGEST_ANSWER + 1).await.is_err());
    }
}
