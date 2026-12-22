//! Clients that try to use up everything: requests at a time, requests per second, TLS
//! handshakes, and requests that they keep open with a few bytes now and then.
#![allow(clippy::unwrap_used)]

mod common;

use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};

use common::{
    Proxy, get,
    http2::{END_HEADERS, END_STREAM, HEADERS, RST_STREAM, connect, frame, get as get_http2},
    https::Https,
    plain_config, read_all, status,
};
use elisx_proxy::Limits;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpSocket, TcpStream},
    task::JoinSet,
    time::{Instant, sleep, timeout},
};

const SHORT: Duration = Duration::from_millis(300);
const GREEDY: &str = "127.0.0.1";
const OTHER: &str = "127.0.0.2";
const THIRD: &str = "127.0.0.3";
const METRICS: &str = "[health]\naddress = \"127.0.0.1:0\"\nmetrics = true\n";

/// Knows how many requests it has at a time, and the most that it ever had.
struct Backend {
    address: SocketAddr,
    running: Arc<AtomicUsize>,
    most: Arc<AtomicUsize>,
    _task: JoinSet<()>,
}

impl Backend {
    async fn start() -> Self {
        let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = socket.local_addr().unwrap();
        let (running, most) = (Arc::<AtomicUsize>::default(), Arc::<AtomicUsize>::default());
        let (now, peak) = (running.clone(), most.clone());
        let mut task = JoinSet::new();
        task.spawn(async move {
            let mut requests = JoinSet::new();
            while let Ok((stream, _)) = socket.accept().await {
                let (now, peak) = (now.clone(), peak.clone());
                requests.spawn(async move {
                    peak.fetch_max(now.fetch_add(1, SeqCst) + 1, SeqCst);
                    let _ = answer(stream).await;
                    now.fetch_sub(1, SeqCst);
                });
            }
        });
        Self {
            address,
            running,
            most,
            _task: task,
        }
    }

    /// Waits until this many requests are running.
    async fn busy_with(&self, requests: usize) {
        let reached = async {
            while self.running.load(SeqCst) != requests {
                sleep(Duration::from_millis(10)).await;
            }
        };
        let is_reached = timeout(Duration::from_secs(10), reached).await.is_ok();
        assert!(is_reached, "{} running", self.running.load(SeqCst));
    }
}

async fn answer(mut stream: TcpStream) -> std::io::Result<()> {
    const HEAD: &[u8] = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n";
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await?);
    }
    let head = String::from_utf8(head).unwrap();
    match head.split(' ').nth(1).unwrap() {
        "/silent" => while stream.read_u8().await.is_ok() {},
        "/work" => {
            sleep(Duration::from_millis(50)).await;
            stream.write_all(HEAD).await?;
        }
        "/events" => {
            stream.write_all(HEAD).await?;
            for _ in 0..4 {
                stream.write_all(b"event\n").await?;
                sleep(2 * SHORT).await;
            }
        }
        "/pause" => {
            stream.write_all(HEAD).await?;
            stream.write_all(b"event\n").await?;
            sleep(Duration::from_secs(8)).await;
            stream.write_all(b"event\n").await?;
        }
        "/endless" => {
            stream.write_all(HEAD).await?;
            loop {
                stream.write_all(&[b'x'; 64 * 1024]).await?;
            }
        }
        _ => {
            let length = head.find("content-length: ").map(|at| &head[at + 16..]);
            let length = length.and_then(|text| text.lines().next());
            let mut body = vec![0; length.map_or(0, |length| length.parse().unwrap())];
            stream.read_exact(&mut body).await?;
            stream.write_all(HEAD).await?;
        }
    }
    Ok(())
}

/// The pause is longer than the idle time and the 5 seconds in which a connection may end.
#[tokio::test(flavor = "multi_thread")]
async fn backend_may_be_silent_for_longer_on_some_routes() {
    let events = async |setting: &str| {
        let backend = Backend::start().await;
        let limits = Limits {
            idle: Duration::from_secs(1),
            ..Limits::default()
        };
        let path = format!("path = \"/\"\n{setting}");
        let config = config(&backend, "", "").replace("path = \"/\"", &path);
        let proxy = Proxy::start(&config, limits.clone());
        let mut https = Https::start(backend.address, limits);
        let config = https.config.replace("path = \"/\"", &path);
        https.proxy.activate(&config).unwrap();
        let port = https.proxy.addresses[0].port();
        let url = format!("https://a.example:{port}/pause");
        let options = ["--http2", url.as_str()];
        let (http1, (_, http2)) = tokio::join!(
            ask(&proxy, GREEDY, "/pause"),
            https.curl("a.example", "a.example", &options),
        );
        [http1, http2].map(|answer| answer.matches("event\n").count())
    };
    let (usual, patient) = tokio::join!(events(""), events("idle_seconds = 75"));
    assert_eq!(usual, [1, 1]);
    assert_eq!(patient, [2, 2]);
}

/// The route only helps while there is an answer.
#[tokio::test]
async fn connection_without_a_request_stays_idle_only_for_the_usual_time() {
    let backend = Backend::start().await;
    let limits = Limits {
        idle: SHORT,
        ..Limits::default()
    };
    let config = plain_config(([127, 0, 0, 1], backend.address.port()).into());
    let config = config.replace("path = \"/\"", "path = \"/\"\nidle_seconds = 75");
    let proxy = Proxy::start(&config, limits);
    let start = Instant::now();
    proxy
        .exchange("GET /a HTTP/1.1\r\nHost: example.com\r\n\r\n")
        .await;
    assert!(start.elapsed() < 10 * SHORT);
}

async fn connect_from(address: &str, proxy: &Proxy) -> TcpStream {
    let socket = TcpSocket::new_v4().unwrap();
    socket
        .bind(format!("{address}:0").parse().unwrap())
        .unwrap();
    socket.connect(proxy.addresses[0]).await.unwrap()
}

/// Sends a request without waiting for the answer.
async fn send(proxy: &Proxy, from: &str, path: &str) -> TcpStream {
    let mut stream = connect_from(from, proxy).await;
    stream.write_all(get(path).as_bytes()).await.unwrap();
    stream
}

async fn ask(proxy: &Proxy, from: &str, path: &str) -> String {
    read_all(&mut send(proxy, from, path).await).await
}

/// The figure for a limit. `proxy` needs `METRICS`.
async fn limited(proxy: &Proxy, limit: &str) -> u64 {
    let mut stream = TcpStream::connect(*proxy.addresses.last().unwrap())
        .await
        .unwrap();
    stream.write_all(get("/metrics").as_bytes()).await.unwrap();
    let text = read_all(&mut stream).await;
    let start = format!("elisx_limited_total{{limit=\"{limit}\"}} ");
    let mut figures = text.lines().filter_map(|line| line.strip_prefix(&start));
    figures.next().unwrap().parse().unwrap()
}

fn config(backend: &Backend, upstream: &str, limits: &str) -> String {
    let upstream = format!("name = \"app\"\n{upstream}");
    plain_config(backend.address).replace("name = \"app\"", &upstream)
        + &format!("[limits]\n{limits}\n{METRICS}")
}

#[tokio::test]
async fn one_client_cannot_occupy_a_backend() {
    let backend = Backend::start().await;
    let config = config(&backend, "max_requests = 2\nmax_waiting = 0", "");
    let proxy = Proxy::start(&config, Limits::default());

    let _held = send(&proxy, GREEDY, "/silent").await;
    backend.busy_with(1).await;
    let refused = ask(&proxy, GREEDY, "/").await;
    assert_eq!(status(&refused), "503");
    assert!(refused.contains("retry-after: 1\r\n"), "{refused}");
    assert_eq!(status(&ask(&proxy, OTHER, "/").await), "200");
    assert_eq!(status(&ask(&proxy, GREEDY, "/old").await), "307");

    let _held_too = send(&proxy, OTHER, "/silent").await;
    backend.busy_with(2).await;
    assert_eq!(status(&ask(&proxy, THIRD, "/").await), "503");
    assert_eq!(limited(&proxy, "backend_full").await, 2);
}

#[tokio::test]
async fn small_backend_survives_many_clients() {
    let backend = Backend::start().await;
    let config = config(&backend, "max_requests = 4", "");
    let proxy = Proxy::start(&config, Limits::default());

    let mut waiting = Vec::new();
    for number in 0..100 {
        let from = format!("127.0.1.{}", 1 + number % 10);
        waiting.push(send(&proxy, &from, "/work").await);
    }
    for mut stream in waiting {
        assert_eq!(status(&read_all(&mut stream).await), "200");
    }
    assert_eq!(backend.most.load(SeqCst), 4);
}

#[tokio::test]
async fn nobody_waits_for_a_busy_backend_without_end() {
    let backend = Backend::start().await;
    let limits = Limits {
        backend_wait: SHORT,
        ..Limits::default()
    };
    let proxy = Proxy::start(&config(&backend, "max_requests = 1", ""), limits);

    let held = send(&proxy, GREEDY, "/silent").await;
    backend.busy_with(1).await;
    assert_eq!(status(&ask(&proxy, OTHER, "/").await), "503");
    assert_eq!(limited(&proxy, "backend_wait").await, 1);

    drop(held);
    backend.busy_with(0).await;
    assert_eq!(status(&ask(&proxy, OTHER, "/").await), "200");
}

/// The backend is busy until the client has the whole answer, not only its beginning.
#[tokio::test]
async fn answer_occupies_the_backend_until_its_end() {
    let backend = Backend::start().await;
    let config = config(&backend, "max_requests = 1\nmax_waiting = 0", "");
    let proxy = Proxy::start(&config, Limits::default());

    let mut reading = send(&proxy, GREEDY, "/endless").await;
    reading.read_exact(&mut [0; 1024]).await.unwrap();
    assert_eq!(status(&ask(&proxy, OTHER, "/").await), "503");

    drop(reading);
    backend.busy_with(0).await;
    assert_eq!(status(&ask(&proxy, OTHER, "/").await), "200");
}

#[tokio::test]
async fn requests_at_a_time_are_limited() {
    let backend = Backend::start().await;
    let limits = "requests = 3\nrequests_per_client = 2";
    let proxy = Proxy::start(&config(&backend, "", limits), Limits::default());

    let first = send(&proxy, GREEDY, "/silent").await;
    let _second = send(&proxy, GREEDY, "/silent").await;
    backend.busy_with(2).await;
    assert_eq!(status(&ask(&proxy, GREEDY, "/old").await), "429");
    let _third = send(&proxy, OTHER, "/silent").await;
    backend.busy_with(3).await;
    assert_eq!(status(&ask(&proxy, THIRD, "/old").await), "503");
    assert_eq!(limited(&proxy, "requests_per_client").await, 1);
    assert_eq!(limited(&proxy, "requests").await, 1);

    drop(first);
    backend.busy_with(2).await;
    assert_eq!(status(&ask(&proxy, GREEDY, "/old").await), "307");
}

#[tokio::test]
async fn route_has_its_own_limit_in_addition_to_the_site() {
    let backend = Backend::start().await;
    let config = config(&backend, "", "")
        .replace(
            "hosts =",
            "limit = { requests_per_second = 1, burst = 5 }\nhosts =",
        )
        .replace(
            "path = \"/old\"",
            "path = \"/old\"\nlimit = { requests_per_second = 1, burst = 2 }",
        );
    let proxy = Proxy::start(&config, Limits::default());

    let mut answers = Vec::new();
    for path in ["/old", "/old/x", "/old", "/", "/", "/"] {
        let answer = ask(&proxy, GREEDY, path).await;
        answers.push(status(&answer).to_owned());
    }
    assert_eq!(answers, ["307", "307", "429", "200", "200", "429"]);
    assert_eq!(status(&ask(&proxy, OTHER, "/old").await), "307");
    assert_eq!(limited(&proxy, "request_rate").await, 2);
}

/// Starts a handshake like an attacker that only wants to cost time. Returns whether the
/// server answers.
async fn handshake(proxy: &Proxy, from: &str) -> bool {
    let mut stream = connect_from(from, proxy).await;
    // Nothing that TLS knows, so the answer is an alert.
    let _ = stream.write_all(b"GET / HTTP/1.1\r\n\r\n").await;
    let mut answer = [0; 1];
    matches!(stream.read(&mut answer).await, Ok(1))
}

#[tokio::test(flavor = "multi_thread")]
async fn handshake_flood_is_stopped_before_it_costs_time() {
    let backend = Backend::start().await;
    let mut https = Https::start(backend.address, Limits::default());
    let limited_config = https.config.clone() + "[limits]\nhandshakes_per_client = 1\n" + METRICS;
    https.proxy.activate(&limited_config).unwrap();

    let mut answered = 0;
    for _ in 0..50 {
        answered += usize::from(handshake(&https.proxy, GREEDY).await);
    }
    assert!((5..10).contains(&answered), "{answered}");
    let refused = limited(&https.proxy, "handshakes_per_client").await;
    assert_eq!(refused, 50 - answered as u64);
    assert!(handshake(&https.proxy, OTHER).await);

    // A new configuration does not help the attacker, unless it changes the limit.
    https.proxy.activate(&limited_config).unwrap();
    let mut again = 0;
    for _ in 0..10 {
        again += usize::from(handshake(&https.proxy, GREEDY).await);
    }
    assert!(again < 5, "{again}");
}

/// Parts of an answer have a size of 16 KiB, so a low rate would give the client much time.
const FAST: &str = "min_client_rate = 1_000_000\n";

fn impatient() -> Limits {
    Limits {
        client_patience: SHORT,
        ..Limits::default()
    }
}

/// Every byte counts as activity, so the idle time alone never ends this.
#[tokio::test]
async fn upload_in_drops_is_ended() {
    let backend = Backend::start().await;
    let config = config(&backend, "max_requests = 1", "");
    let mut proxy = Proxy::start(&config, impatient());
    let drip = async |proxy: &Proxy| {
        let mut stream = connect_from(GREEDY, proxy).await;
        let head = "POST / HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\
                    Content-Length: 20\r\n\r\n";
        stream.write_all(head.as_bytes()).await.unwrap();
        for _ in 0..20 {
            sleep(SHORT / 6).await;
            let _ = stream.write_all(b"x").await;
        }
        read_all(&mut stream).await
    };

    assert_eq!(status(&drip(&proxy).await), "408");
    assert_eq!(limited(&proxy, "slow_upload").await, 1);
    backend.busy_with(0).await;

    let any_rate = config.replace("hosts =", "min_client_rate = 0\nhosts =");
    proxy.activate(&any_rate).unwrap();
    assert_eq!(status(&drip(&proxy).await), "200");
}

#[tokio::test]
async fn upload_that_stops_is_ended() {
    let backend = Backend::start().await;
    let proxy = Proxy::start(&config(&backend, "", ""), impatient());
    let start = Instant::now();
    let request = "POST / HTTP/1.1\r\nHost: example.com\r\nContent-Length: 20\r\n\r\nx";
    assert_eq!(status(&proxy.exchange(request).await), "408");
    assert!(start.elapsed() < 10 * SHORT);
}

#[tokio::test]
async fn download_in_drops_is_ended() {
    let backend = Backend::start().await;
    let config = config(&backend, "max_requests = 1", "");
    let config = config.replace("hosts =", &format!("{FAST}hosts ="));
    let proxy = Proxy::start(&config, impatient());

    let mut stream = send(&proxy, GREEDY, "/endless").await;
    backend.busy_with(1).await;
    let reading = tokio::spawn(async move {
        while stream.read_u8().await.is_ok() {
            sleep(Duration::from_millis(20)).await;
        }
    });
    backend.busy_with(0).await;
    assert_eq!(limited(&proxy, "slow_download").await, 1);
    assert_eq!(status(&ask(&proxy, OTHER, "/").await), "200");
    reading.abort();
}

/// Other requests keep the connection busy, so its idle time never ends the one that the
/// client does not read.
#[tokio::test(flavor = "multi_thread")]
async fn unread_answer_is_ended_on_a_busy_http2_connection() {
    const COMPLETE: u8 = END_HEADERS | END_STREAM;
    let backend = Backend::start().await;
    let mut https = Https::start(backend.address, impatient());
    let config = https.config.replace("hosts =", &format!("{FAST}hosts ="));
    https.proxy.activate(&config).unwrap();
    let (mut sender, mut receiver) = connect(&https, &[]).await;
    sender
        .send(&frame(HEADERS, COMPLETE, 1, &get_http2("/endless")))
        .await;
    backend.busy_with(1).await;
    let others = tokio::spawn(async move {
        for stream in (3..).step_by(2) {
            let request = frame(HEADERS, COMPLETE, stream, &get_http2("/a"));
            if !sender.send(&request).await {
                return;
            }
            sleep(SHORT / 5).await;
        }
    });

    // Only the last request is ended, the others continue to get answers.
    let (mut ended, mut answered_after) = (false, 0);
    let watching = async {
        while answered_after < 5 {
            let next = receiver.next().await.unwrap();
            ended |= backend.most.load(SeqCst) > 1 && backend.running.load(SeqCst) == 0;
            answered_after += usize::from(ended && next.kind == HEADERS);
            assert!(next.kind != RST_STREAM || next.stream == 1);
        }
    };
    timeout(Duration::from_secs(10), watching).await.unwrap();
    others.abort();
}

/// Server-sent events and long polling: the silence of the backend is not the fault of the
/// client.
#[tokio::test]
async fn silence_of_the_backend_is_no_slow_client() {
    let backend = Backend::start().await;
    let config = config(&backend, "", "").replace("hosts =", &format!("{FAST}hosts ="));
    let proxy = Proxy::start(&config, impatient());
    let answer = ask(&proxy, GREEDY, "/events").await;
    assert_eq!(answer.matches("event\n").count(), 4, "{answer}");
    assert_eq!(limited(&proxy, "slow_download").await, 0);
}

/// All of them have begun a handshake, so places for unfinished ones would be gone.
#[tokio::test(flavor = "multi_thread")]
async fn unfinished_handshakes_keep_nobody_out() {
    let backend = Backend::start().await;
    let https = Https::start(backend.address, Limits::default());
    let mut open = Vec::new();
    for index in 0..1000 {
        let address = format!("127.0.1.{}", 1 + index / 100);
        let mut stream = connect_from(&address, &https.proxy).await;
        // The head of a TLS record, whose content never comes.
        stream.write_all(&[22, 3, 1, 2, 0]).await.unwrap();
        open.push(stream);
    }
    let visitor = timeout(Duration::from_secs(5), handshake(&https.proxy, OTHER));
    assert_eq!(visitor.await, Ok(true), "nobody else can connect");
    drop(open);
}
