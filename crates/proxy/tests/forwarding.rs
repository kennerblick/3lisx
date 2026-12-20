#![allow(clippy::unwrap_used)]

mod common;

use common::{BIG, Backend, Proxy, plain_config, read_all, status};
use elisx_proxy::Limits;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

#[tokio::test]
async fn request_and_response_are_passed_on() {
    let backend = Backend::start().await;
    let proxy = Proxy::plain(backend.address, Limits::default());

    let response = proxy
        .exchange(
            "POST /a%20b?q=1 HTTP/1.1\r\nHost: example.com\r\nX-Forwarded-For: 6.6.6.6\r\n\
             X-Real-IP: 6.6.6.6\r\n\
             Content-Length: 5\r\nConnection: close\r\n\r\nhello",
        )
        .await;

    assert_eq!(status(&response), "200");
    for expected in [
        "POST /a%20b?q=1\n",
        "host: example.com\n",
        "x-forwarded-for: 127.0.0.1\n",
        "x-real-ip: 127.0.0.1\n",
        "x-forwarded-proto: http\n",
        "body: 5 bytes\n",
    ] {
        assert!(response.contains(expected), "{expected:?} in {response}");
    }
    assert!(!response.contains("6.6.6.6"));
    assert!(!response.contains("x-internal"));
}

/// Nothing in the configuration says that the backend believes these headers.
#[tokio::test]
async fn nobody_chooses_their_own_name_without_a_login() {
    let backend = Backend::start().await;
    let proxy = Proxy::plain(backend.address, Limits::default());
    for name in [
        "Remote-User",
        "Remote_User",
        "Remote.User",
        "REMOTE-GROUPS",
        "X-Remote-User",
        "X-Auth-Request-User",
        "X_Auth_Request_Email",
        "X-Forwarded-User",
        "X-Forwarded-Preferred-Username",
        "X-Forwarded-Ssl",
        "X-Forwarded-Server",
        "X-WebAuth-User",
        "X-Authentik-Username",
        "X-Client-IP",
        "True-Client-IP",
        "CF-Connecting-IP",
        "X-Original-Host",
        "X-SSL-Client-Verify",
    ] {
        let request =
            common::get("/").replace("Connection", &format!("{name}: forged\r\nConnection"));
        let response = proxy.exchange(&request).await;
        assert_eq!(status(&response), "200");
        assert!(!response.contains("forged"), "{response}");
    }
    let request = common::get("/").replace("Connection", "X-Own: kept\r\nConnection");
    assert!(proxy.exchange(&request).await.contains("x-own: kept\n"));
}

/// Fields after the body would come too late for every check.
#[tokio::test]
async fn trailers_do_not_reach_the_backend() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let proxy = Proxy::plain(listener.local_addr().unwrap(), Limits::default());
    let request = "POST / HTTP/1.1\r\nHost: example.com\r\nTE: trailers\r\n\
         Trailer: Remote-User, X-Late\r\nTransfer-Encoding: chunked\r\n\r\n\
         5\r\nhello\r\n0\r\nRemote-User: forged\r\nX-Late: forged\r\n\r\n";
    let backend = async {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut seen = Vec::new();
        while !seen.ends_with(b"0\r\n\r\n") && !seen.ends_with(b"forged\r\n\r\n") {
            assert_ne!(stream.read_buf(&mut seen).await.unwrap(), 0);
        }
        let answer = b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        stream.write_all(answer).await.unwrap();
        String::from_utf8(seen).unwrap().to_lowercase()
    };
    let (seen, response) = tokio::join!(backend, proxy.exchange(request));
    assert_eq!(status(&response), "200");
    assert!(seen.contains("5\r\nhello\r\n"), "{seen}");
    assert!(
        !seen.contains("forged") && !seen.contains("trailer"),
        "{seen}"
    );
}

#[tokio::test]
async fn large_bodies_are_streamed() {
    let backend = Backend::start().await;
    let proxy = Proxy::plain(backend.address, Limits::default());

    assert!(proxy.get("/big").await.len() > BIG);

    let mut stream = proxy.connect().await;
    let head = format!(
        "POST / HTTP/1.1\r\nHost: example.com\r\nContent-Length: {BIG}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    stream.write_all(&vec![b'x'; BIG]).await.unwrap();
    let response = read_all(&mut stream).await;
    assert!(response.contains(&format!("body: {BIG} bytes")));
}

#[tokio::test]
async fn redirect_keeps_host_and_uri() {
    let backend = Backend::start().await;
    let proxy = Proxy::plain(backend.address, Limits::default());

    let response = proxy.get("/old/x?q=1").await;

    assert_eq!(status(&response), "307");
    assert!(response.contains("location: https://example.com/new/old/x?q=1\r\n"));
    assert_eq!(backend.requests(), 0);
}

#[tokio::test]
async fn unsuitable_requests_never_reach_the_backend() {
    let backend = Backend::start().await;
    let proxy = Proxy::plain(backend.address, Limits::default());

    for (head, expected) in [
        ("GET / HTTP/1.1\r\nHost: other.com", "421"),
        ("GET / HTTP/1.1\r\nHost: 127.0.0.1", "421"),
        ("GET / HTTP/1.1\r\nAccept: */*", "400"),
        (
            "GET / HTTP/1.1\r\nHost: example.com\r\nHost: example.com",
            "400",
        ),
        ("GET http://other.com/ HTTP/1.1\r\nHost: example.com", "400"),
        ("GET /a/../b HTTP/1.1\r\nHost: example.com", "400"),
        ("TRACE / HTTP/1.1\r\nHost: example.com", "501"),
        (
            "CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443",
            "501",
        ),
    ] {
        let response = proxy
            .exchange(&format!("{head}\r\nConnection: close\r\n\r\n"))
            .await;
        assert_eq!(status(&response), expected, "{head}");
    }
    assert_eq!(backend.requests(), 0);
}

#[tokio::test]
async fn unreachable_backend_gives_502() {
    let unused = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = unused.local_addr().unwrap();
    drop(unused);
    let proxy = Proxy::plain(address, Limits::default());

    let response = proxy.get("/").await;

    assert_eq!(status(&response), "502");
    assert!(!response.contains(&address.to_string()), "{response}");
}

#[tokio::test]
async fn servers_are_used_in_turn() {
    let (first, second) = (Backend::start().await, Backend::start().await);
    let config = common::balanced_config(&[first.address, second.address]);
    let proxy = Proxy::start(&config, Limits::default());

    for _ in 0..4 {
        proxy.get("/").await;
    }

    assert_eq!((first.requests(), second.requests()), (2, 2));
}

/// CVE-2021-40438 and CVE-2021-44224 (Apache).
#[tokio::test]
async fn request_cannot_choose_another_server() {
    let (backend, internal) = (Backend::start().await, Backend::start().await);
    let proxy = Proxy::plain(backend.address, Limits::default());
    let other = internal.address;
    let filler = "A".repeat(5000);

    for target in [
        format!("/?unix:{filler}|http://{other}/"),
        format!("/?unix:|http://{other}/"),
        format!("/@{other}/"),
        format!("//{other}/"),
        format!("/http://{other}/"),
    ] {
        let response = proxy.get(&target).await;
        assert!(response.contains(&target), "{target}");
    }
    let request = format!("GET http://{other}/ HTTP/1.1\r\nConnection: close\r\n\r\n");
    assert_eq!(status(&proxy.exchange(&request).await), "421");
    assert_eq!((backend.requests(), internal.requests()), (5, 0));
}

#[tokio::test]
async fn headers_of_a_site_are_set_in_all_its_responses() {
    let backend = Backend::start().await;
    let config = plain_config(backend.address);
    let proxy = Proxy::start(&config, Limits::default());
    let response = proxy.get("/").await;
    assert!(response.contains("server: backend\r\n"), "{response}");

    let rules = "[[site]]\nheaders = { Server = \"\", X-Frame-Options = \"DENY\" }";
    let proxy = Proxy::start(&config.replace("[[site]]", rules), Limits::default());
    for (path, expected) in [("/", "200"), ("/old", "307"), ("/a/../b", "400")] {
        let response = proxy.get(path).await;
        assert_eq!(status(&response), expected);
        assert!(response.contains("x-frame-options: DENY\r\n"), "{response}");
        assert!(!response.contains("server:"), "{response}");
    }
    let request = "GET / HTTP/1.1\r\nHost: other.com\r\nConnection: close\r\n\r\n";
    assert!(!proxy.exchange(request).await.contains("x-frame-options"));
}

/// Links in mails and answers would lead visitors to another service on the same name.
#[tokio::test]
async fn client_cannot_choose_the_port_in_links() {
    let backend = Backend::start().await;
    let proxy = Proxy::plain(backend.address, Limits::default());
    let port = proxy.addresses[0].port();
    let ask = async |host: &str| {
        let request = format!("GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
        proxy.exchange(&request).await
    };
    for wrong in [port - 1, 443, 1, 0] {
        assert_eq!(status(&ask(&format!("example.com:{wrong}")).await), "421");
    }
    assert_eq!(backend.requests(), 0);

    let own = format!("example.com:{port}");
    for (host, expected) in [
        ("example.com", "example.com"),
        ("example.com:80", "example.com"),
        ("example.com:0080", "example.com"),
        (&own, &own),
        (&format!("example.com:0{port}"), &own),
    ] {
        let response = ask(host).await;
        for name in ["host", "x-forwarded-host"] {
            let line = format!("\n{name}: {expected}\n");
            assert!(response.contains(&line), "{host}: {response}");
        }
    }
}
