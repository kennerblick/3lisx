use std::{net::SocketAddr, sync::Arc, time::Duration};

use tokio::{
    net::{TcpListener, TcpStream},
    sync::{Semaphore, watch},
    task::JoinSet,
    time::sleep,
};

use crate::{clients::Clients, connection::Connection, limits::Limits, listener::Listener, log};

const PAUSE_AFTER_ACCEPT_ERROR: Duration = Duration::from_millis(100);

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
        slots: Arc<Semaphore>,
        clients: Clients,
    ) -> (Self, Acceptor) {
        let (current, receiver) = watch::channel(Arc::new(listener));
        let acceptor = Acceptor {
            socket: socket.clone(),
            current: Current(receiver),
            limits,
            slots,
            clients,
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

    /// Completes when the endpoint is closed.
    pub async fn closed(&mut self) {
        while self.0.changed().await.is_ok() {}
    }
}

pub struct Acceptor {
    socket: Arc<TcpListener>,
    current: Current,
    limits: Arc<Limits>,
    slots: Arc<Semaphore>,
    clients: Clients,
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
    /// Clients with too many connections are turned away before TLS costs anything.
    async fn next_connection(&self) -> impl Future<Output = ()> + use<> {
        let slot = self.slots.clone().acquire_owned().await;
        let (stream, client, admission) = loop {
            let (stream, client) = accept(&self.socket).await;
            if let Some(admission) = self.clients.admit(client.ip()) {
                break (stream, client, admission);
            }
        };
        let connection = Connection {
            client,
            current: self.current.clone(),
            limits: self.limits.clone(),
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
                return (stream, client);
            }
            Err(e) => {
                log::event("accept failed", e);
                sleep(PAUSE_AFTER_ACCEPT_ERROR).await;
            }
        }
    }
}
