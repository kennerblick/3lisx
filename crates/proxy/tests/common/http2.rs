//! An HTTP/2 client that also sends what no library would send.

use std::{sync::Arc, time::Duration};

use rustls::{
    RootCertStore,
    pki_types::{CertificateDer, ServerName, pem::PemObject},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, ReadHalf, WriteHalf, split},
    net::TcpStream,
    time::timeout,
};
use tokio_rustls::{TlsConnector, client::TlsStream};

use super::https::Https;

pub const DATA: u8 = 0;
pub const HEADERS: u8 = 1;
pub const RST_STREAM: u8 = 3;
pub const SETTINGS: u8 = 4;
pub const PING: u8 = 6;
pub const GOAWAY: u8 = 7;
pub const WINDOW_UPDATE: u8 = 8;
pub const CONTINUATION: u8 = 9;

pub const END_STREAM: u8 = 1;
pub const END_HEADERS: u8 = 4;

const PATIENCE: Duration = Duration::from_secs(20);

pub struct Frame {
    pub kind: u8,
    pub stream: u32,
    pub payload: Vec<u8>,
}

pub struct Sender(WriteHalf<TlsStream<TcpStream>>);
pub struct Receiver(ReadHalf<TlsStream<TcpStream>>);

/// Connects to `a.example` with TLS.
pub async fn connect_tls(https: &Https, protocol: &str) -> TlsStream<TcpStream> {
    let certificate = https.directory.join("a.example");
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from_pem_file(certificate).unwrap())
        .unwrap();
    let mut config = elisx_tls::client_config(roots).unwrap();
    config.alpn_protocols = vec![protocol.into()];
    let name = ServerName::try_from("a.example").unwrap();
    TlsConnector::from(Arc::new(config))
        .connect(name, https.proxy.connect().await)
        .await
        .unwrap()
}

/// Connects to `a.example` and sends the preface with these settings.
pub async fn connect(https: &Https, settings: &[u8]) -> (Sender, Receiver) {
    let (receiver, sender) = split(connect_tls(https, "h2").await);
    let mut sender = Sender(sender);
    let mut start = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n".to_vec();
    start.extend(frame(SETTINGS, 0, 0, settings));
    assert!(sender.send(&start).await);
    (sender, Receiver(receiver))
}

impl Sender {
    /// False once the server has closed the connection.
    pub async fn send(&mut self, bytes: &[u8]) -> bool {
        let sent = timeout(PATIENCE, self.0.write_all(bytes)).await;
        sent.is_ok_and(|result| result.is_ok())
    }
}

impl Receiver {
    /// `None` once the server has closed the connection.
    pub async fn next(&mut self) -> Option<Frame> {
        timeout(PATIENCE, self.read_frame())
            .await
            .expect("server neither answered nor closed the connection")
    }

    async fn read_frame(&mut self) -> Option<Frame> {
        let mut head = [0; 9];
        self.0.read_exact(&mut head).await.ok()?;
        let length = u32::from_be_bytes([0, head[0], head[1], head[2]]);
        let mut payload = vec![0; usize::try_from(length).unwrap()];
        self.0.read_exact(&mut payload).await.ok()?;
        Some(Frame {
            kind: head[3],
            stream: u32::from_be_bytes([head[5], head[6], head[7], head[8]]),
            payload,
        })
    }

    /// Waits until the server ends the connection.
    pub async fn closed(&mut self) {
        while self.next().await.is_some_and(|frame| frame.kind != GOAWAY) {}
    }
}

pub fn frame(kind: u8, flags: u8, stream: u32, payload: &[u8]) -> Vec<u8> {
    let length = u32::try_from(payload.len()).unwrap().to_be_bytes();
    let mut frame = vec![length[1], length[2], length[3], kind, flags];
    frame.extend(stream.to_be_bytes());
    frame.extend(payload);
    frame
}

/// Header fields without compression, so that they can contain anything.
pub fn fields(fields: &[(&str, &str)]) -> Vec<u8> {
    let mut block = Vec::new();
    for (name, value) in fields {
        block.push(0);
        for text in [name, value] {
            push_length(&mut block, text.len());
            block.extend(text.as_bytes());
        }
    }
    block
}

/// Integer with a prefix of seven bits, see RFC 7541, section 5.1.
fn push_length(block: &mut Vec<u8>, length: usize) {
    let Some(mut rest) = length.checked_sub(127) else {
        block.push(u8::try_from(length).unwrap());
        return;
    };
    block.push(127);
    while rest >= 128 {
        block.push(u8::try_from(rest % 128 + 128).unwrap());
        rest /= 128;
    }
    block.push(u8::try_from(rest).unwrap());
}

/// The header fields of an ordinary request.
pub fn get(path: &str) -> Vec<u8> {
    fields(&[
        (":method", "GET"),
        (":scheme", "https"),
        (":authority", "a.example"),
        (":path", path),
    ])
}
