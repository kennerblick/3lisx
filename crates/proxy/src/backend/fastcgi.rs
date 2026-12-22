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

#[cfg(fuzzing)]
pub use self::answer::read_fuzzed;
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
            Self::Unix(path) => {
                let stream = tokio::net::UnixStream::connect(path).await?;
                check_owner(path, stream.peer_cred()?.uid()).await?;
                Ok(Box::new(stream))
            }
            #[cfg(not(unix))]
            Self::Unix(_) => Err(io::ErrorKind::Unsupported.into()),
        }
    }

    async fn connect_within(&self, limit: Duration) -> io::Result<Box<dyn Stream>> {
        let result = timeout(limit, self.connect()).await;
        result.unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
    }
}

/// Where everybody can create files, anybody could have put a socket in place of the real one
/// and would get all requests, with passwords and cookies.
#[cfg(unix)]
async fn check_owner(path: &std::path::Path, server: u32) -> io::Result<()> {
    if server == 0 || server == rustix::process::geteuid().as_raw() {
        return Ok(());
    }
    let directory = tokio::fs::metadata(path.parent().unwrap_or(path)).await?;
    let mode = std::os::unix::fs::MetadataExt::mode(&directory);
    match mode & 0o002 {
        0 => Ok(()),
        _ => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "user {server} could have put the socket there, because everybody can write to \
                 its directory"
            ),
        )),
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

#[cfg(all(test, unix))]
mod tests {
    use std::{
        fs::{self, Permissions},
        os::unix::fs::PermissionsExt,
    };

    use super::*;

    #[tokio::test]
    async fn sockets_of_strangers_are_not_used() {
        let name = format!("elisx-owner-{}", std::process::id());
        let directory = std::env::temp_dir().join(name);
        fs::create_dir(&directory).unwrap();
        let allow = |mode| fs::set_permissions(&directory, Permissions::from_mode(mode)).unwrap();
        let socket = directory.join("php.sock");
        let own = rustix::process::geteuid().as_raw();
        let stranger = own + 1;

        allow(0o755);
        assert!(check_owner(&socket, stranger).await.is_ok());
        for mode in [0o777, 0o1777] {
            allow(mode);
            assert!(check_owner(&socket, stranger).await.is_err());
            assert!(check_owner(&socket, own).await.is_ok());
            assert!(check_owner(&socket, 0).await.is_ok());
        }
        fs::remove_dir(&directory).unwrap();
    }
}
