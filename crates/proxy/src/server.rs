use std::{io, net::SocketAddr, sync::Arc, time::Duration};

use elisx_config::Config;
use socket2::{Domain, Socket, Type};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{Semaphore, watch},
    task::JoinSet,
    time::sleep,
};

use crate::{
    connection::Connection,
    health,
    limits::Limits,
    listener::{Listener, listeners},
    log,
};

const BACKLOG: i32 = 1024;
const PAUSE_AFTER_ACCEPT_ERROR: Duration = Duration::from_millis(100);

/// A server whose addresses are bound but which does not answer yet.
pub struct Server {
    sockets: Vec<(TcpListener, Arc<Listener>)>,
    health: Option<TcpListener>,
    limits: Arc<Limits>,
}

impl Server {
    /// Expects a configuration that passed all checks. Must be called inside a
    /// Tokio runtime.
    pub fn bind(config: &Config, limits: Limits) -> Result<Self, String> {
        let mut sockets = Vec::new();
        for (settings, listener) in config.listeners.iter().zip(listeners(config, &limits)?) {
            sockets.push((bind(settings.address)?, Arc::new(listener)));
        }
        let health = config.health.as_ref();
        Ok(Self {
            sockets,
            health: health.map(|health| bind(health.address)).transpose()?,
            limits: Arc::new(limits),
        })
    }

    /// All listeners in the order of the configuration, then the health endpoint.
    pub fn addresses(&self) -> io::Result<Vec<SocketAddr>> {
        let listeners = self.sockets.iter().map(|(socket, _)| socket);
        listeners
            .chain(&self.health)
            .map(TcpListener::local_addr)
            .collect()
    }

    /// Answers requests until `shutdown` completes, then lets running requests
    /// finish.
    pub async fn run(self, shutdown: impl Future<Output = ()>) {
        let (stop, stopped) = watch::channel(false);
        let slots = Arc::new(Semaphore::new(self.limits.connections));
        let mut loops = JoinSet::new();
        for (socket, listener) in self.sockets {
            let acceptor = Acceptor {
                listener,
                limits: self.limits.clone(),
                slots: slots.clone(),
                stop: stopped.clone(),
            };
            loops.spawn(acceptor.run(socket));
        }
        if let Some(socket) = self.health {
            loops.spawn(health::serve(socket, stopped));
        }
        shutdown.await;
        let _ = stop.send(true);
        loops.join_all().await;
    }
}

struct Acceptor {
    listener: Arc<Listener>,
    limits: Arc<Limits>,
    slots: Arc<Semaphore>,
    stop: watch::Receiver<bool>,
}

impl Acceptor {
    async fn run(self, socket: TcpListener) {
        let mut connections = JoinSet::new();
        let mut stop = self.stop.clone();
        loop {
            tokio::select! {
                _ = stop.wait_for(|stop| *stop) => break,
                _ = connections.join_next(), if !connections.is_empty() => {}
                connection = self.accept(&socket) => {
                    connections.spawn(connection);
                }
            }
        }
        drop(socket);
        connections.join_all().await;
    }

    /// Waits for a free slot and a client, and returns the task that serves it.
    async fn accept(&self, socket: &TcpListener) -> impl Future<Output = ()> + use<> {
        let slot = self.slots.clone().acquire_owned().await;
        let (stream, client) = accept(socket).await;
        let connection = Connection {
            client,
            listener: self.listener.clone(),
            limits: self.limits.clone(),
            stop: self.stop.clone(),
        };
        async move {
            let _slot = slot;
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

fn bind(address: SocketAddr) -> Result<TcpListener, String> {
    open(address).map_err(|e| format!("cannot listen on {address}: {e}"))
}

fn open(address: SocketAddr) -> io::Result<TcpListener> {
    let socket = Socket::new(Domain::for_address(address), Type::STREAM, None)?;
    if address.is_ipv6() {
        socket.set_only_v6(true)?;
    }
    socket.set_reuse_address(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(&address.into())?;
    socket.listen(BACKLOG)?;
    TcpListener::from_std(socket.into())
}
