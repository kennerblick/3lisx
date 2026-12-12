use std::{net::SocketAddr, pin::pin, sync::Arc, time::Duration};

use hyper::{
    server::conn::{http1, http2},
    service::service_fn,
};
use hyper_util::{
    rt::{TokioExecutor, TokioIo, TokioTimer},
    server::graceful::GracefulConnection,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    sync::watch,
    time::timeout,
};

use crate::{
    activity::Activity,
    handler::{Origin, handle},
    limits::Limits,
    listener::Listener,
};

const GOODBYE: Duration = Duration::from_secs(5);

pub struct Connection {
    pub client: SocketAddr,
    pub listener: Arc<Listener>,
    pub limits: Arc<Limits>,
    /// Becomes true when the server stops.
    pub stop: watch::Receiver<bool>,
}

impl Connection {
    pub async fn serve(self, stream: TcpStream) {
        let Some(acceptor) = self.listener.tls.clone() else {
            return self.serve_http1(stream, None).await;
        };
        let handshake = timeout(self.limits.tls_handshake, acceptor.accept(stream));
        let Ok(Ok(stream)) = handshake.await else {
            return;
        };
        let session = stream.get_ref().1;
        let server_name = session.server_name().map(str::to_ascii_lowercase);
        if session.alpn_protocol() == Some(b"h2") {
            self.serve_http2(stream, server_name).await;
        } else {
            self.serve_http1(stream, server_name).await;
        }
    }

    async fn serve_http1<S>(self, stream: S, server_name: Option<String>)
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let origin = self.origin(server_name);
        let service = service_fn({
            let origin = origin.clone();
            move |request| handle(origin.clone(), request)
        });
        let connection = http1::Builder::new()
            .timer(TokioTimer::new())
            .header_read_timeout(self.limits.request_header)
            .max_header_size(self.limits.header_bytes)
            .max_buf_size(2 * self.limits.header_bytes)
            .serve_connection(TokioIo::new(stream), service);
        self.drive(connection, &origin.activity).await;
    }

    async fn serve_http2<S>(self, stream: S, server_name: Option<String>)
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let origin = self.origin(server_name);
        let service = service_fn({
            let origin = origin.clone();
            move |request| handle(origin.clone(), request)
        });
        let header_bytes = u32::try_from(self.limits.header_bytes).unwrap_or(u32::MAX);
        let connection = http2::Builder::new(TokioExecutor::new())
            .timer(TokioTimer::new())
            .max_header_list_size(header_bytes)
            .max_concurrent_streams(self.limits.streams_per_connection)
            .serve_connection(TokioIo::new(stream), service);
        self.drive(connection, &origin.activity).await;
    }

    fn origin(&self, server_name: Option<String>) -> Arc<Origin> {
        Arc::new(Origin {
            listener: self.listener.clone(),
            client: self.client.ip(),
            server_name,
            activity: Activity::new(None),
        })
    }

    /// Runs the connection until it ends, stalls or the server stops.
    async fn drive(mut self, connection: impl GracefulConnection, activity: &Activity) {
        let mut connection = pin!(connection);
        let stopping = tokio::select! {
            _ = connection.as_mut() => return,
            () = activity.stalled(self.limits.idle) => false,
            _ = self.stop.wait_for(|stop| *stop) => true,
        };
        connection.as_mut().graceful_shutdown();
        let patience = if stopping {
            self.limits.shutdown
        } else {
            GOODBYE
        };
        let _ = timeout(patience, connection).await;
    }
}
