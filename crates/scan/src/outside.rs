use std::{
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use elisx_config::{Config, Protocol, Site};
use elisx_tls::{client_config, system_roots};
use http_body_util::Empty;
use hyper::{
    Request,
    body::Bytes,
    client::conn::http1,
    header::{HOST, HeaderValue, USER_AGENT},
    http::response::Parts,
};
use hyper_util::rt::TokioIo;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    task::JoinSet,
    time::timeout,
};
use tokio_rustls::{TlsConnector, rustls::pki_types::ServerName};

use crate::{
    Finding,
    answer::{judge_encrypted, judge_unencrypted},
    configuration::{listeners_of, unencrypted},
    rules::{FAILING, Rule, TLS_FAILED, UNREACHABLE},
};

const PATIENCE: Duration = Duration::from_secs(10);

/// A site can have any number of listeners.
const MOST_AT_A_TIME: usize = 10;

type Found = (&'static Rule, String);

/// Asks for the start page of every host on every listener of the site, once.
pub async fn check(config: &Config, site: &Site, hosts: &[String]) -> Result<Vec<Finding>, String> {
    let tls = client_config(system_roots()).map_err(|e| e.to_string())?;
    let tls = TlsConnector::from(Arc::new(tls));
    let redirects = unencrypted(site).next().is_none();
    let mut visits = JoinSet::new();
    let mut results = Vec::new();
    for listener in listeners_of(config, site) {
        let tls = match listener.protocol {
            Protocol::Https => Some(tls.clone()),
            Protocol::Http if redirects => None,
            // Already known to serve content.
            Protocol::Http => continue,
        };
        for host in hosts {
            if visits.len() == MOST_AT_A_TIME {
                results.extend(visits.join_next().await.and_then(Result::ok));
            }
            let visit = visit(host.clone(), reachable(listener.address), tls.clone());
            let host = host.clone();
            visits.spawn(async move { (host, visit.await) });
        }
    }
    results.extend(visits.join_all().await);
    results.sort_by(|(a, _), (b, _)| a.cmp(b));
    let findings = results.into_iter().flat_map(|(host, found)| {
        found.into_iter().map(move |(rule, observed)| Finding {
            rule,
            host: Some(host.clone()),
            observed,
        })
    });
    Ok(findings.collect())
}

/// Where this machine reaches a listener. The name of the site is not looked up: it could lead
/// to an internal service of somebody else.
fn reachable(mut listener: SocketAddr) -> SocketAddr {
    if listener.ip().is_unspecified() {
        listener.set_ip(match listener {
            SocketAddr::V4(_) => Ipv4Addr::LOCALHOST.into(),
            SocketAddr::V6(_) => Ipv6Addr::LOCALHOST.into(),
        });
    }
    listener
}

async fn visit(host: String, address: SocketAddr, tls: Option<TlsConnector>) -> Vec<Found> {
    let port = address.port();
    let answer = async {
        let stream = in_time(&UNREACHABLE, TcpStream::connect(address)).await?;
        let Some(tls) = &tls else {
            let request = ask(stream, with_port(&host, port, 80));
            return in_time(&FAILING, request).await;
        };
        let name = ServerName::try_from(host.clone())
            .map_err(|e| (&TLS_FAILED, format!("port {port}: {e}")))?;
        let stream = in_time(&TLS_FAILED, tls.connect(name, stream)).await?;
        let request = ask(stream, with_port(&host, port, 443));
        in_time(&FAILING, request).await
    };
    match answer.await {
        Ok(answer) if tls.is_some() => judge_encrypted(&answer),
        Ok(answer) => judge_unencrypted(&answer).into_iter().collect(),
        Err((rule, reason)) => vec![(rule, format!("port {port}: {reason}"))],
    }
}

/// A failed step leads to this finding.
async fn in_time<T, E: ToString>(
    rule: &'static Rule,
    step: impl Future<Output = Result<T, E>>,
) -> Result<T, Found> {
    match timeout(PATIENCE, step).await {
        Ok(result) => result.map_err(|e| (rule, e.to_string())),
        Err(_) => Err((rule, "no answer in time".into())),
    }
}

fn with_port(host: &str, port: u16, usual: u16) -> String {
    if port == usual {
        host.into()
    } else {
        format!("{host}:{port}")
    }
}

/// Only the head of the answer is read.
async fn ask(
    stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    host: String,
) -> Result<Parts, hyper::Error> {
    let (mut sender, connection) = http1::handshake(TokioIo::new(stream)).await?;
    let mut task = JoinSet::new();
    task.spawn(connection);
    let mut request = Request::new(Empty::<Bytes>::new());
    let headers = request.headers_mut();
    if let Ok(host) = host.parse() {
        headers.insert(HOST, host);
    }
    headers.insert(USER_AGENT, HeaderValue::from_static("3lisx-check"));
    Ok(sender.send_request(request).await?.into_parts().0)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        time::sleep,
    };

    use super::*;

    const REDIRECT: &str = "HTTP/1.1 301 Moved\r\nLocation: https://a.example/\r\n\r\n";

    fn site(protocol: &str, port: u16) -> Config {
        let text = format!(
            r#"
            version = 1
            [[listener]]
            name = "front"
            address = "127.0.0.1:{port}"
            protocol = "{protocol}"
            [[site]]
            hosts = ["localhost"]
            listeners = ["front"]
            [[site.route]]
            path = "/"
            redirect = "https://{{host}}{{uri}}"
            "#
        );
        elisx_config::parse(&text).unwrap()
    }

    /// Checks a site whose listener is a server with this answer.
    async fn found(protocol: &'static str, answer: &'static str) -> Vec<&'static str> {
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let config = site(protocol, server.local_addr().unwrap().port());
        let mut task = JoinSet::new();
        task.spawn(async move {
            let (mut stream, _) = server.accept().await.unwrap();
            let mut request = [0; 1024];
            let length = stream.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..length]);
            if protocol == "http" {
                assert!(request.starts_with("GET / HTTP/1.1\r\n"), "{request}");
                assert!(request.contains("host: localhost:"), "{request}");
            }
            stream.write_all(answer.as_bytes()).await.unwrap();
        });
        ids(&config).await
    }

    async fn ids(config: &Config) -> Vec<&'static str> {
        let site = &config.sites[0];
        let findings = check(config, site, &site.hosts).await.unwrap();
        findings.iter().map(|finding| finding.rule.id).collect()
    }

    #[tokio::test]
    async fn every_step_can_fail() {
        assert_eq!(found("http", REDIRECT).await, Vec::<&str>::new());
        let page = "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n";
        assert_eq!(found("http", page).await, ["no-redirect"]);
        assert_eq!(found("http", "").await, ["failing"]);
        assert_eq!(found("https", page).await, ["tls-failed"]);

        let unused = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let config = site("http", unused.local_addr().unwrap().port());
        drop(unused);
        assert_eq!(ids(&config).await, ["unreachable"]);
    }

    /// The name leads to another service of this machine, for example after a change of its
    /// DNS entry.
    #[tokio::test]
    async fn internal_services_are_not_asked() {
        let internal = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = internal.local_addr().unwrap();
        let mut config = site("http", address.port());
        config.listeners[0].address.set_ip([127, 0, 0, 2].into());
        tokio::select! {
            found = ids(&config) => assert_eq!(found, ["unreachable"]),
            _ = internal.accept() => panic!("the internal service was asked"),
        }
    }

    #[tokio::test]
    async fn only_some_listeners_are_asked_at_a_time() {
        const LISTENERS: u8 = 40;
        let server = TcpListener::bind("0.0.0.0:0").await.unwrap();
        let port = server.local_addr().unwrap().port();
        let mut config = site("http", port);
        let listener = config.listeners.remove(0);
        for i in 1..=LISTENERS {
            let mut listener = listener.clone();
            listener.name = format!("front-{i}");
            listener.address.set_ip([127, 0, 0, i].into());
            config.sites[0].listeners.push(listener.name.clone());
            config.listeners.push(listener);
        }
        let (now, most) = (Arc::<AtomicUsize>::default(), Arc::<AtomicUsize>::default());
        let (asked, peak) = (now.clone(), most.clone());
        let mut task = JoinSet::new();
        task.spawn(async move {
            let mut answers = JoinSet::new();
            loop {
                let (mut stream, _) = server.accept().await.unwrap();
                peak.fetch_max(asked.fetch_add(1, SeqCst) + 1, SeqCst);
                let asked = asked.clone();
                answers.spawn(async move {
                    let _ = stream.read(&mut [0; 1024]).await.unwrap();
                    sleep(Duration::from_millis(50)).await;
                    asked.fetch_sub(1, SeqCst);
                    stream.write_all(REDIRECT.as_bytes()).await.unwrap();
                });
            }
        });
        // Each one was asked, otherwise it would be reported.
        assert_eq!(ids(&config).await, Vec::<&str>::new());
        let most = most.load(SeqCst);
        assert!((2..=MOST_AT_A_TIME).contains(&most), "{most}");
    }

    #[test]
    fn listeners_on_all_addresses_are_reached_locally() {
        for (listener, expected) in [
            ("0.0.0.0:443", "127.0.0.1:443"),
            ("[::]:443", "[::1]:443"),
            ("192.0.2.1:80", "192.0.2.1:80"),
        ] {
            let expected: SocketAddr = expected.parse().unwrap();
            assert_eq!(reachable(listener.parse().unwrap()), expected);
        }
    }
}
