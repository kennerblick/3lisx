use std::{
    net::SocketAddr,
    pin::{Pin, pin},
    sync::{Arc, Mutex},
    time::Duration,
};

use hyper::{
    server::conn::{http1, http2},
    service::service_fn,
};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    time::timeout,
};

use crate::{
    activity::Activity,
    delivery::Deliveries,
    endpoint::Current,
    gate::Gate,
    handler::{Origin, Place, handle},
    limits::Limits,
    log::{HandshakeFailure, Tls},
    processing::in_turns,
    websocket::Tunnel,
};

const GOODBYE: Duration = Duration::from_secs(5);
/// Bytes of each HTTP/2 answer that wait for the client. The default of hyper is 400 KiB, and
/// a client that reads nothing gets that for every request.
const UNSENT: usize = 64 * 1024;
/// The same for each connection with TLS, already encrypted.
const UNSENT_TLS: usize = 32 * 1024;

pub struct Connection {
    pub client: SocketAddr,
    /// Of the listener.
    pub port: u16,
    pub current: Current,
    pub limits: Arc<Limits>,
    pub gate: Arc<Gate>,
}

/// What the TLS handshake has agreed on. Empty without TLS.
#[derive(Default)]
struct Session {
    server_name: Option<String>,
    tls: Option<Tls>,
}

impl Connection {
    pub async fn serve(self, stream: TcpStream) {
        let Some(acceptor) = self.current.get().tls.clone() else {
            return self.serve_http1(stream, Session::default()).await;
        };
        let handshake = in_turns(acceptor.accept(stream));
        let handshake = timeout(self.limits.tls_handshake, handshake);
        let mut stream = match handshake.await {
            Ok(Ok(stream)) => stream,
            Ok(Err(error)) => return self.log_failure(&HandshakeFailure::from(&error)),
            Err(_) => return self.log_failure(&HandshakeFailure::Incomplete("too slow".into())),
        };
        let session = stream.get_mut().1;
        session.set_buffer_limit(Some(UNSENT_TLS));
        let is_http2 = session.alpn_protocol() == Some(b"h2");
        let tls = Tls::of(session);
        let session = Session {
            server_name: session.server_name().map(str::to_ascii_lowercase),
            tls: Some(tls),
        };
        self.current.get().metrics.handshake(tls);
        if is_http2 {
            self.serve_http2(stream, session).await;
        } else {
            self.serve_http1(stream, session).await;
        }
    }

    fn log_failure(&self, failure: &HandshakeFailure) {
        let listener = self.current.get();
        let client = self.client.ip();
        listener
            .logs
            .handshake_failed(&listener.name, client, failure);
    }

    async fn serve_http1<S>(mut self, stream: S, session: Session)
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let origin = self.origin(session);
        let service = service_fn({
            let origin = origin.clone();
            move |request| handle(origin.clone(), request)
        });
        let connection = http1::Builder::new()
            .timer(TokioTimer::new())
            .header_read_timeout(self.limits.request_header)
            .max_header_size(self.limits.header_bytes)
            .max_buf_size(self.limits.header_bytes)
            .serve_connection(TokioIo::new(stream), service)
            .with_upgrades();
        self.drive(connection, |c| c.graceful_shutdown(), &origin)
            .await;
        if let Some((tunnel, place)) = origin.take_tunnel() {
            self.serve_websocket(tunnel, place).await;
        }
    }

    async fn serve_http2<S>(mut self, stream: S, session: Session)
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let origin = self.origin(session);
        let service = service_fn({
            let origin = origin.clone();
            move |request| handle(origin.clone(), request)
        });
        let header_bytes = u32::try_from(self.limits.header_bytes).unwrap_or(u32::MAX);
        let connection = http2::Builder::new(TokioExecutor::new())
            .timer(TokioTimer::new())
            .max_header_list_size(header_bytes)
            .max_concurrent_streams(self.limits.streams_per_connection)
            .max_send_buf_size(UNSENT)
            .serve_connection(TokioIo::new(stream), service);
        self.drive(connection, |c| c.graceful_shutdown(), &origin)
            .await;
    }

    /// Has no natural end to wait for, so it ends at once when the address is closed, or when
    /// its route is gone or has changed. Clients connect again.
    async fn serve_websocket(&mut self, tunnel: Tunnel, place: Place) {
        let activity = Activity::new(None);
        tokio::select! {
            () = tunnel.run(&activity) => {}
            () = activity.stalled(self.limits.websocket_idle) => {}
            () = self.current.ended(|listener| !place.still_exists(listener)) => {}
        }
    }

    fn origin(&self, session: Session) -> Arc<Origin> {
        Arc::new(Origin {
            current: self.current.clone(),
            gate: self.gate.clone(),
            client: self.client.ip(),
            port: self.port,
            server_name: session.server_name,
            tls: session.tls,
            activity: Activity::new(None),
            deliveries: Deliveries::default(),
            tunnel: Mutex::default(),
            place: Mutex::default(),
        })
    }

    /// Runs the connection until it ends, stalls or its address is closed.
    async fn drive<C: Future>(
        &mut self,
        connection: C,
        graceful_shutdown: impl FnOnce(Pin<&mut C>),
        origin: &Origin,
    ) {
        let mut connection = pin!(connection);
        let closing = tokio::select! {
            _ = connection.as_mut() => return,
            () = origin.idle(self.limits.idle) => false,
            () = origin.deliveries.end_slow_ones(self.limits.client_patience / 2) => false,
            () = self.current.closed() => true,
        };
        graceful_shutdown(connection.as_mut());
        let patience = if closing {
            self.limits.shutdown
        } else {
            GOODBYE
        };
        let _ = timeout(patience, connection).await;
    }
}
