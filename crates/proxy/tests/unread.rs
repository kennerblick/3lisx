//! Clients that ask for large files and never read them. Each answer waits in memory, and
//! 3lisx once accepted several hundred KiB of it, enough for 2.5 GiB with 5,000 requests.
#![allow(clippy::unwrap_used)]

mod common;

use std::{fs, time::Duration};

use common::{
    Backend,
    http2::{END_HEADERS, END_STREAM, HEADERS, WINDOW_UPDATE, connect, connect_tls, frame, get},
    https::Https,
};
use elisx_proxy::Limits;
use serde_json::Value;
use tokio::{io::AsyncWriteExt, time::sleep};

const STREAMS: usize = 32;

/// 3lisx with a file of 20 MiB, which gives up on clients soon.
async fn start() -> Https {
    let backend = Backend::start().await;
    let limits = Limits {
        client_patience: Duration::from_secs(1),
        ..Limits::default()
    };
    let mut https = Https::start(backend.address, limits);
    fs::write(https.directory.join("large"), vec![1; 20 << 20]).unwrap();
    let files = format!("root = {:?}\nmin_client_rate = 100000", https.directory);
    let log = format!(
        "\n[[log]]\nformat = \"json\"\nfile = {:?}",
        https.directory.join("test.log")
    );
    let config = https.config.replace("upstream = \"app\"", &files) + &log;
    https.proxy.activate(&config).unwrap();
    https
}

/// KiB that 3lisx has read for each answer, once it has given up on all of them.
async fn read_for_nobody(https: &Https, answers: usize) -> usize {
    loop {
        let log = fs::read_to_string(https.directory.join("test.log")).unwrap_or_default();
        if log.matches('\n').count() == answers {
            let bytes = log.lines().map(|line| {
                let entry: Value = serde_json::from_str(line).unwrap();
                assert_eq!(entry["status"], 200);
                assert_eq!(entry["complete"], false);
                usize::try_from(entry["bytes"].as_u64().unwrap()).unwrap()
            });
            return (bytes.sum::<usize>() / answers) >> 10;
        }
        sleep(Duration::from_millis(50)).await;
    }
}

/// The buffers of Linux on both sides count as well.
#[tokio::test(flavor = "multi_thread")]
async fn http1_answer_waits_in_small_buffers() {
    let https = start().await;
    let mut client = connect_tls(&https, "http/1.1").await;
    let request = b"GET /large HTTP/1.1\r\nHost: a.example\r\n\r\n";
    client.write_all(request).await.unwrap();

    let read = read_for_nobody(&https, 1).await;
    assert!(read < 1024, "{read} KiB");
}

/// The client has room for everything, as far as HTTP/2 knows.
#[tokio::test(flavor = "multi_thread")]
async fn http2_answers_wait_in_small_buffers() {
    let https = start().await;
    let window = (u32::MAX >> 1).to_be_bytes();
    let (mut sender, _receiver) = connect(&https, &[&[0, 4][..], &window].concat()).await;
    let rest = ((u32::MAX >> 1) - 65_535).to_be_bytes();
    assert!(sender.send(&frame(WINDOW_UPDATE, 0, 0, &rest)).await);
    for stream in (1..).step_by(2).take(STREAMS) {
        let request = frame(HEADERS, END_HEADERS | END_STREAM, stream, &get("/large"));
        assert!(sender.send(&request).await);
    }

    let read = read_for_nobody(&https, STREAMS).await;
    assert!(read < 200, "{read} KiB");
}
