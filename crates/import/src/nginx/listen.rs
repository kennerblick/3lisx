use std::{
    collections::BTreeMap,
    net::{Ipv4Addr, SocketAddr},
};

use elisx_config::{Listener, Protocol};

use crate::{
    Level::{Differs, LeftOut},
    directive::Directive,
    note::Notes,
    output::listeners,
};

/// All addresses of the configuration.
#[derive(Default)]
pub struct Listeners(BTreeMap<SocketAddr, Listener>);

impl Listeners {
    /// An address speaks HTTPS as soon as one server says so.
    pub fn collect<'a>(servers: impl Iterator<Item = &'a Directive>) -> Self {
        let sockets = servers.flat_map(sockets);
        Self(listeners(sockets.filter_map(|(_, socket)| socket.ok())))
    }

    /// Those of one server.
    pub fn of_server(&self, notes: &mut Notes, server: &Directive) -> Vec<Listener> {
        let mut listeners: Vec<Listener> = Vec::new();
        for (listen, socket) in sockets(server) {
            let listener = socket.and_then(|(address, _)| {
                let message = "another server uses this port on all addresses, and 3lisx cannot \
                               use it for a single one in addition";
                self.0.get(&address).ok_or(message)
            });
            match listener {
                Ok(listener) => {
                    explain(notes, listen, listener);
                    if !listeners.iter().any(|l| l.name == listener.name) {
                        listeners.push(listener.clone());
                    }
                }
                Err(message) => notes.add(LeftOut, listen, message),
            }
        }
        listeners
    }

    pub fn into_parts(self) -> Vec<Listener> {
        self.0.into_values().collect()
    }
}

/// An address and whether it is for HTTPS.
type Socket = Result<(SocketAddr, bool), &'static str>;

/// Every `listen` of a server. Without one, NGINX uses port 80.
fn sockets(server: &Directive) -> Vec<(&Directive, Socket)> {
    let https = server.named("ssl").any(|ssl| ssl.argument(0) == "on");
    let sockets: Vec<_> = server
        .named("listen")
        .map(|listen| (listen, socket(listen, https)))
        .collect();
    if sockets.is_empty() {
        let address = (Ipv4Addr::UNSPECIFIED, 80).into();
        return vec![(server, Ok((address, https)))];
    }
    sockets
}

fn socket(listen: &Directive, https: bool) -> Socket {
    if listen.has("quic") {
        return Err("HTTP/3 is not supported");
    }
    if listen.has("proxy_protocol") {
        return Err("the PROXY protocol is not supported");
    }
    let text = listen.argument(0);
    let with_port = match text {
        _ if text.parse::<u16>().is_ok() => format!("0.0.0.0:{text}"),
        _ if text.parse::<Ipv4Addr>().is_ok() || text.ends_with(']') => format!("{text}:80"),
        _ => text
            .replacen("*:", "0.0.0.0:", 1)
            .replacen("localhost:", "127.0.0.1:", 1),
    };
    let address = with_port.parse::<SocketAddr>().ok();
    let address = address.filter(|address| address.port() > 0);
    let address = address.ok_or("only a port with or without an IP address is possible")?;
    Ok((address, https || listen.has("ssl")))
}

fn explain(notes: &mut Notes, listen: &Directive, listener: &Listener) {
    if listener.protocol == Protocol::Https {
        let message = "only TLS 1.3 is possible, unless the listener gets tls_profile = \
                       \"compatibility\"";
        notes.add(Differs, listen, message);
    }
    if listen.has("default_server") || listen.has("default") {
        let message = "requests for unknown hosts get status 421 instead of this site";
        notes.add(Differs, listen, message);
    }
    if listen.has("ipv6only=off") {
        let message = "only for IPv6, IPv4 needs its own listener";
        notes.add(Differs, listen, message);
    }
}
