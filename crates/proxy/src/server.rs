use std::{io, net::SocketAddr, sync::Arc};

use elisx_config::{Config, Health};
use elisx_tls::LoadedCertificates;
use socket2::{Domain, Socket, Type};
use tokio::{net::TcpListener, task::JoinSet};

use crate::{
    cache::Cache,
    challenges::Challenges,
    clients::Clients,
    endpoint::Endpoint,
    gate::Gate,
    health,
    limits::Limits,
    listener::{self, Listener},
    log::Logs,
    metrics::{CertificateInUse, Configured, Metrics},
};

const BACKLOG: i32 = 1024;

/// A running server. Dropping it ends all connections at once, [`Server::stop`]
/// lets running requests finish.
pub struct Server {
    limits: Arc<Limits>,
    challenges: Challenges,
    gate: Arc<Gate>,
    metrics: Metrics,
    endpoints: Vec<Endpoint>,
    health: Option<HealthEndpoint>,
    /// Each configuration starts with an empty one.
    cache: Arc<Cache>,
    logs: Arc<Logs>,
    /// Serve the endpoints, including removed ones with running requests.
    tasks: JoinSet<()>,
}

struct HealthEndpoint {
    configured: SocketAddr,
    socket: Arc<TcpListener>,
    /// Ends when this is dropped.
    _task: JoinSet<()>,
}

/// Everything a configuration needs, ready to be switched to.
struct Prepared {
    limits: elisx_config::Limits,
    configured: Configured,
    cache: Arc<Cache>,
    logs: Arc<Logs>,
    listeners: Vec<(elisx_config::Listener, Listener, Arc<TcpListener>)>,
    health: Option<(SocketAddr, Arc<TcpListener>)>,
}

impl Server {
    /// Expects a configuration that passed all checks, with the certificates that were
    /// checked. Must be called inside a Tokio runtime.
    pub fn start(
        config: &Config,
        certificates: &LoadedCertificates,
        limits: Limits,
    ) -> Result<Self, String> {
        let connections = Clients::default();
        let metrics = Metrics::new(connections.clone());
        let gate = Gate::new(limits.connections, connections, metrics.clone());
        let mut server = Self {
            gate: Arc::new(gate),
            metrics,
            limits: Arc::new(limits),
            challenges: Challenges::default(),
            endpoints: Vec::new(),
            health: None,
            cache: Arc::default(),
            logs: Arc::default(),
            tasks: JoinSet::new(),
        };
        server.activate(config, certificates)?;
        Ok(server)
    }

    /// Replaces the running configuration. Running requests finish with the old
    /// one. After an error, the old configuration stays in force unchanged.
    pub fn activate(
        &mut self,
        config: &Config,
        certificates: &LoadedCertificates,
    ) -> Result<(), String> {
        let prepared = self.prepare(config, certificates)?;
        self.switch_to(prepared);
        Ok(())
    }

    /// All listeners in the order of the configuration, then the health endpoint.
    pub fn addresses(&self) -> io::Result<Vec<SocketAddr>> {
        let listeners = self.endpoints.iter().map(Endpoint::socket);
        let health = self.health.iter().map(|health| &health.socket);
        listeners
            .chain(health)
            .map(|socket| socket.local_addr())
            .collect()
    }

    /// Answers published here are given on all HTTP listeners.
    pub fn challenges(&self) -> &Challenges {
        &self.challenges
    }

    pub fn certificates(&self) -> Vec<CertificateInUse> {
        self.metrics.certificates()
    }

    /// Answers are asked from the backends again.
    pub fn clear_cache(&self) {
        self.cache.clear();
    }

    /// For programs that rename log files, such as logrotate.
    pub fn reopen_logs(&self) {
        self.logs.reopen();
    }

    pub async fn stop(mut self) {
        self.health = None;
        self.endpoints.clear();
        self.tasks.join_all().await;
        self.logs.flush();
    }

    fn prepare(
        &self,
        config: &Config,
        certificates: &LoadedCertificates,
    ) -> Result<Prepared, String> {
        let cache = Arc::default();
        let logs = Arc::new(Logs::open(&config.logs, &self.logs)?);
        let (listeners, configured) = listener::build(
            config,
            certificates,
            &self.limits,
            &self.challenges,
            &self.metrics,
            &cache,
            &logs,
        )?;
        let mut prepared = Vec::new();
        for (settings, listener) in config.listeners.iter().zip(listeners) {
            let socket = self.listener_socket(settings.address)?;
            prepared.push((settings.clone(), listener, socket));
        }
        let health = match &config.health {
            Some(Health { address, .. }) => Some((*address, self.health_socket(*address)?)),
            None => None,
        };
        Ok(Prepared {
            limits: config.limits.clone(),
            configured,
            cache,
            logs,
            listeners: prepared,
            health,
        })
    }

    /// Must not fail, because there is no way back.
    fn switch_to(&mut self, prepared: Prepared) {
        self.gate.set_limits(&prepared.limits);
        self.metrics.set_configured(prepared.configured);
        self.cache = prepared.cache;
        self.logs = prepared.logs;
        let mut old = std::mem::take(&mut self.endpoints);
        for (settings, listener, socket) in prepared.listeners {
            let unchanged = old.iter().position(|endpoint| endpoint.fits(&settings));
            let endpoint = if let Some(index) = unchanged {
                let endpoint = old.swap_remove(index);
                endpoint.update(listener);
                endpoint
            } else {
                let (endpoint, acceptor) = Endpoint::new(
                    settings,
                    listener,
                    socket,
                    self.limits.clone(),
                    self.gate.clone(),
                );
                self.tasks.spawn(acceptor.run());
                endpoint
            };
            self.endpoints.push(endpoint);
        }
        self.switch_health_to(prepared.health);
        while self.tasks.try_join_next().is_some() {}
    }

    fn switch_health_to(&mut self, health: Option<(SocketAddr, Arc<TcpListener>)>) {
        let configured = health.as_ref().map(|(address, _)| *address);
        if self.health.as_ref().map(|health| health.configured) == configured {
            return;
        }
        self.health = health.map(|(configured, socket)| {
            let mut task = JoinSet::new();
            task.spawn(health::serve(socket.clone(), self.metrics.clone()));
            HealthEndpoint {
                configured,
                socket,
                _task: task,
            }
        });
    }

    fn listener_socket(&self, address: SocketAddr) -> Result<Arc<TcpListener>, String> {
        let mut endpoints = self.endpoints.iter();
        match endpoints.find(|endpoint| endpoint.address() == address) {
            Some(endpoint) => Ok(endpoint.socket().clone()),
            None => bind(address),
        }
    }

    fn health_socket(&self, address: SocketAddr) -> Result<Arc<TcpListener>, String> {
        match &self.health {
            Some(health) if health.configured == address => Ok(health.socket.clone()),
            _ => bind(address),
        }
    }
}

fn bind(address: SocketAddr) -> Result<Arc<TcpListener>, String> {
    open(address)
        .map(Arc::new)
        .map_err(|e| format!("cannot listen on {address}: {e}"))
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
