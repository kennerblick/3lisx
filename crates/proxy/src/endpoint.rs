use std::{net::SocketAddr, sync::Arc, time::Duration};

#[cfg(target_os = "linux")]
use socket2::SockRef;
use tokio::{
    net::{TcpListener, TcpStream},
    sync::watch,
    task::JoinSet,
    time::sleep,
};

use crate::{connection::Connection, gate::Gate, limits::Limits, listener::Listener, log};

const PAUSE_AFTER_ACCEPT_ERROR: Duration = Duration::from_millis(100);
/// Bytes of each connection that Linux keeps until the client has room for them. Without it,
/// several MiB. What is already on its way does not count, so downloads stay fast.
#[cfg(target_os = "linux")]
const UNSENT: u32 = 128 * 1024;

/// An open address with the listener that currently answers there. Dropping it
/// closes the address, running requests finish.
pub struct Endpoint {
    settings: elisx_config::Listener,
    socket: Arc<TcpListener>,
    current: watch::Sender<Arc<Listener>>,
}

impl Endpoint {
    pub fn new(
        settings: elisx_config::Listener,
        listener: Listener,
        socket: Arc<TcpListener>,
        limits: Arc<Limits>,
        gate: Arc<Gate>,
    ) -> (Self, Acceptor) {
        let (current, receiver) = watch::channel(Arc::new(listener));
        let acceptor = Acceptor {
            port: socket.local_addr().unwrap_or(settings.address).port(),
            socket: socket.clone(),
            current: Current(receiver),
            limits,
            gate,
        };
        let endpoint = Self {
            settings,
            socket,
            current,
        };
        (endpoint, acceptor)
    }

    pub fn address(&self) -> SocketAddr {
        self.settings.address
    }

    pub fn socket(&self) -> &Arc<TcpListener> {
        &self.socket
    }

    /// Whether existing connections may continue with these settings. After a
    /// change of protocol or TLS profile they must not.
    pub fn fits(&self, settings: &elisx_config::Listener) -> bool {
        self.settings.address == settings.address
            && self.settings.protocol == settings.protocol
            && self.settings.tls_profile == settings.tls_profile
    }

    pub fn update(&self, listener: Listener) {
        self.current.send_replace(Arc::new(listener));
    }
}

/// The listener in force right now. Each request asks for it once and keeps it
/// until its end.
#[derive(Clone)]
pub struct Current(watch::Receiver<Arc<Listener>>);

impl Current {
    pub fn get(&self) -> Arc<Listener> {
        self.0.borrow().clone()
    }

    /// Completes when the endpoint is closed or a listener comes into force that `ends` it.
    pub async fn ended(&mut self, ends: impl Fn(&Listener) -> bool) {
        let _ = self.0.wait_for(|listener| ends(listener)).await;
    }

    /// Completes when the endpoint is closed.
    pub async fn closed(&mut self) {
        while self.0.changed().await.is_ok() {}
    }
}

pub struct Acceptor {
    socket: Arc<TcpListener>,
    port: u16,
    current: Current,
    limits: Arc<Limits>,
    gate: Arc<Gate>,
}

impl Acceptor {
    pub async fn run(self) {
        let mut connections = JoinSet::new();
        let mut current = self.current.clone();
        loop {
            tokio::select! {
                biased;
                () = current.closed() => break,
                _ = connections.join_next(), if !connections.is_empty() => {}
                connection = self.next_connection() => {
                    connections.spawn(connection);
                }
            }
        }
        drop(self);
        connections.join_all().await;
    }

    /// Waits for a free slot and a client, and returns the task that serves it.
    async fn next_connection(&self) -> impl Future<Output = ()> + use<> {
        let slot = self.gate.free_slot().await;
        let (stream, client, admission) = loop {
            let (stream, client) = accept(&self.socket).await;
            let uses_tls = self.current.get().tls.is_some();
            if let Some(admission) = self.gate.admit(client.ip(), uses_tls) {
                break (stream, client, admission);
            }
        };
        let connection = Connection {
            client,
            port: self.port,
            current: self.current.clone(),
            limits: self.limits.clone(),
            gate: self.gate.clone(),
        };
        async move {
            let _counted = (slot, admission);
            connection.serve(stream).await;
        }
    }
}

pub async fn accept(socket: &TcpListener) -> (TcpStream, SocketAddr) {
    loop {
        match socket.accept().await {
            Ok((stream, client)) => {
                let _ = stream.set_nodelay(true);
                #[cfg(target_os = "linux")]
                let _ = SockRef::from(&stream).set_tcp_notsent_lowat(UNSENT);
                return (stream, client);
            }
            Err(e) => {
                log::event("accept failed", e);
                sleep(PAUSE_AFTER_ACCEPT_ERROR).await;
            }
        }
    }
}
