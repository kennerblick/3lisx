//! Runs scripts with FastCGI (ADR-0039): one connection for each request, as NGINX does.
//! `params` describes the request, `record` contains the protocol, `exchange` sends and reads
//! at the same time, and `answer` turns the output of the script into a response.

mod answer;
mod exchange;
mod params;
mod record;

use std::{io, path::PathBuf, time::Duration};

use hyper::{Response, StatusCode, body::Body};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    time::timeout,
};

pub use self::{
    answer::ScriptBody,
    params::{remove_ambiguous, request_head},
};
use self::{answer::read_answer, exchange::Exchange};
use super::{Upstream, servers::Address};
use crate::{activity::Activity, answer::Refusal};

pub trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<S: AsyncRead + AsyncWrite + Send + Unpin> Stream for S {}

#[derive(Debug, PartialEq)]
pub enum Socket {
    /// Host and port.
    Tcp(String),
    Unix(PathBuf),
}

impl Socket {
    /// The part of the address after `fastcgi://`.
    pub fn parse(address: &str) -> Self {
        match address.starts_with('/') {
            true => Self::Unix(address.into()),
            false => Self::Tcp(address.into()),
        }
    }

    async fn connect(&self) -> io::Result<Box<dyn Stream>> {
        match self {
            Self::Tcp(address) => {
                let stream = TcpStream::connect(address).await?;
                stream.set_nodelay(true)?;
                Ok(Box::new(stream))
            }
            #[cfg(unix)]
            Self::Unix(path) => Ok(Box::new(tokio::net::UnixStream::connect(path).await?)),
            #[cfg(not(unix))]
            Self::Unix(_) => Err(io::ErrorKind::Unsupported.into()),
        }
    }

    async fn connect_within(&self, limit: Duration) -> io::Result<Box<dyn Stream>> {
        let result = timeout(limit, self.connect()).await;
        result.unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
    }
}

impl Upstream {
    /// Runs a script. `head` comes from `request_head`.
    pub async fn run<B>(
        &self,
        head: Vec<u8>,
        body: B,
        has_body: bool,
        activity: &Activity,
    ) -> Result<Response<ScriptBody>, Refusal>
    where
        B: Body<Data: Send, Error: Into<exchange::Cause> + Send> + Send + Unpin + 'static,
    {
        let stream = self.connect().await?;
        let exchange = Exchange::start(stream, head, body, self.name.clone());
        tokio::select! {
            answer = read_answer(exchange, has_body) => answer,
            () = activity.stalled(self.response_timeout) => {
                Err(Refusal::new(StatusCode::GATEWAY_TIMEOUT, "backend did not respond"))
            }
        }
    }

    /// Another server is only tried if there was no connection.
    async fn connect(&self) -> Result<Box<dyn Stream>, Refusal> {
        let mut failure = "upstream has no FastCGI servers".to_owned();
        for server in self.servers.candidates() {
            let Address::FastCgi(socket) = &server.address else {
                continue;
            };
            match socket.connect_within(self.connect_timeout).await {
                Ok(stream) => {
                    server.answered();
                    return Ok(stream);
                }
                Err(error) => {
                    failure = format!("no connection: {error}");
                    server.unreachable(&failure);
                }
            }
        }
        Err(Refusal::new(StatusCode::BAD_GATEWAY, failure))
    }
}
