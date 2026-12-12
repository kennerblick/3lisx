#![allow(clippy::unwrap_used)]

mod common;

use common::{Backend, Proxy};
use elisx_proxy::Limits;

#[tokio::test]
async fn only_published_challenges_are_answered() {
    let backend = Backend::start().await;
    let proxy = Proxy::plain(backend.address, Limits::default());
    let ask = async |token: &str| {
        let path = format!("/.well-known/acme-challenge/{token}");
        proxy.get(&path).await
    };

    let published = proxy.challenges().publish("token", "answer");
    assert!(ask("token").await.ends_with("\r\n\r\nanswer"));
    assert_eq!(backend.requests(), 0);
    assert!(ask("other").await.contains("GET /.well-known"));

    drop(published);
    assert!(ask("token").await.contains("GET /.well-known"));
}
