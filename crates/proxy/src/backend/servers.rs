use std::{
    collections::VecDeque,
    iter,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use hyper::Uri;
use tokio::time::Instant;

use super::fastcgi::Socket;
use crate::log::event;

pub struct Servers {
    servers: Vec<Arc<Server>>,
    next: AtomicUsize,
}

impl Servers {
    pub fn new(config: &elisx_config::Upstream, pause: Duration) -> Result<Self, String> {
        let servers = config.servers.iter().map(|server| {
            Ok(Arc::new(Server {
                address: Address::parse(server)?,
                upstream: config.name.clone(),
                name: server.clone(),
                pause,
                state: Mutex::default(),
            }))
        });
        Ok(Self {
            servers: servers.collect::<Result<_, String>>()?,
            next: AtomicUsize::new(0),
        })
    }

    pub fn iter(&self) -> impl Iterator<Item = &Arc<Server>> {
        self.servers.iter()
    }

    /// Every server once, in the order in which a request should try them. Failed
    /// servers come last instead of never, because an attempt is better than a
    /// certain error.
    pub fn candidates(&self) -> impl Iterator<Item = &Server> {
        let mut waiting: VecDeque<_> = self.servers.iter().map(Arc::as_ref).collect();
        let turn = self.next.fetch_add(1, Ordering::Relaxed);
        waiting.rotate_left(turn % self.servers.len().max(1));
        iter::from_fn(move || {
            let ready = waiting.iter().position(|server| server.claim());
            if let Some(skipped) = ready {
                // Otherwise the server after a failed one would get its requests too.
                self.next.fetch_add(skipped, Ordering::Relaxed);
            }
            waiting.remove(ready.unwrap_or(0))
        })
    }
}

pub enum Address {
    Http(Uri),
    FastCgi(Socket),
}

impl Address {
    fn parse(server: &str) -> Result<Self, String> {
        match server.strip_prefix("fastcgi://") {
            Some(socket) => Ok(Self::FastCgi(Socket::parse(socket))),
            None => server.parse().map(Self::Http).map_err(|e| format!("{e}")),
        }
    }
}

pub struct Server {
    pub address: Address,
    /// As in the configuration.
    pub name: String,
    upstream: String,
    pause: Duration,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// Set after a failed connection.
    paused_until: Option<Instant>,
    failed_check: bool,
}

impl State {
    fn works(&self) -> bool {
        self.paused_until.is_none() && !self.failed_check
    }
}

impl Server {
    pub fn works(&self) -> bool {
        self.lock().works()
    }

    pub fn answered(&self) {
        self.change("answered a request", |state| state.paused_until = None);
    }

    pub fn unreachable(&self, reason: &str) {
        let until = Instant::now() + self.pause;
        self.change(reason, |state| state.paused_until = Some(until));
    }

    pub fn checked(&self, result: Result<(), String>) {
        match result {
            Ok(()) => self.change("passed its check", |state| *state = State::default()),
            Err(reason) => self.change(&reason, |state| state.failed_check = true),
        }
    }

    /// Whether a request may use this server now. After a pause, a single request
    /// finds out whether the server works again, the others keep skipping it.
    fn claim(&self) -> bool {
        let now = Instant::now();
        let mut state = self.lock();
        match state.paused_until {
            _ if state.failed_check => false,
            None => true,
            Some(until) if now < until => false,
            Some(_) => {
                state.paused_until = Some(now + self.pause);
                true
            }
        }
    }

    fn change(&self, reason: &str, update: impl FnOnce(&mut State)) {
        let (before, after) = {
            let mut state = self.lock();
            let before = state.works();
            update(&mut state);
            (before, state.works())
        };
        let message = match (before, after) {
            (true, false) => "backend failed",
            (false, true) => "backend works again",
            _ => return,
        };
        event(
            message,
            format!("{} {}: {reason}", self.upstream, self.name),
        );
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAUSE: Duration = Duration::from_millis(100);

    fn servers() -> Servers {
        let config = elisx_config::Upstream {
            max_requests: None,
            max_waiting: None,
            name: "app".into(),
            servers: ["http://a:1", "http://b:1", "http://c:1"]
                .map(String::from)
                .into(),
            check: None,
        };
        Servers::new(&config, PAUSE).unwrap()
    }

    fn first_choices(servers: &Servers, count: usize) -> String {
        let choose = |_| &servers.candidates().next().unwrap().name[7..8];
        (0..count).map(choose).collect()
    }

    #[test]
    fn others_share_the_requests_of_a_failed_server() {
        let servers = servers();
        assert_eq!(first_choices(&servers, 6), "abcabc");
        servers.servers[1].unreachable("test");
        assert_eq!(first_choices(&servers, 6), "acacac");
    }

    #[test]
    fn every_server_is_a_candidate_once_and_failed_ones_are_last() {
        let servers = servers();
        servers.servers[0].checked(Err("test".into()));
        let order = servers.candidates().map(|s| &s.name[7..8]);
        assert_eq!(order.collect::<String>(), "bca");
    }

    #[test]
    fn one_request_tries_a_server_after_its_pause() {
        let servers = servers();
        servers.servers[0].unreachable("test");
        std::thread::sleep(PAUSE);
        let choices = first_choices(&servers, 6);
        assert_eq!(choices.matches('a').count(), 1, "{choices}");

        servers.servers[0].answered();
        let choices = first_choices(&servers, 6);
        assert_eq!(choices.matches('a').count(), 2, "{choices}");
    }

    #[test]
    fn only_a_check_ends_a_failed_check() {
        let servers = servers();
        servers.servers[0].checked(Err("test".into()));
        servers.servers[0].answered();
        assert!(!first_choices(&servers, 6).contains('a'));
        servers.servers[0].checked(Ok(()));
        assert!(first_choices(&servers, 6).contains('a'));
    }
}
