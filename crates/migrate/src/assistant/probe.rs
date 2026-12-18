//! Asks every host of a configuration on this machine, before and after the switch.

use std::{net::SocketAddr, thread, time::Duration};

use elisx_config::{Config, Protocol};
use elisx_survey::Client;
use tokio::runtime::Runtime;
use url::Url;

/// How long 3lisx may take to answer after its start.
const ATTEMPTS: usize = 10;

/// The status of the answer, or why there was none.
pub type Answers = Vec<(Url, Result<u16, String>)>;

pub fn ask_all(config: &Config) -> Result<Answers, String> {
    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    let client = Client::new()?;
    Ok(runtime.block_on(async {
        let mut answers = Vec::new();
        for (url, at) in targets(config) {
            let page = client.get_at(&url, Some(at)).await;
            answers.push((url, page.map(|page| page.status.as_u16())));
        }
        answers
    }))
}

/// Asks until 3lisx answers like the old server did, or gives up with the differences.
pub fn wait_for_same(config: &Config, before: &Answers) -> Result<(), String> {
    let mut differences = Vec::new();
    for _ in 0..ATTEMPTS {
        differences = worse(before, &ask_all(config)?);
        if differences.is_empty() {
            return Ok(());
        }
        thread::sleep(Duration::from_secs(1));
    }
    Err(differences.join("\n"))
}

/// Hosts that answered before, but now differently or not at all.
fn worse(before: &Answers, after: &Answers) -> Vec<String> {
    let mut differences = Vec::new();
    for ((url, old), (_, new)) in before.iter().zip(after) {
        match (old, new) {
            (Ok(old), Ok(new)) if old != new => {
                differences.push(format!("{url}: {old} before, now {new}"));
            }
            (Ok(old), Err(problem)) => {
                differences.push(format!("{url}: {old} before, now {problem}"));
            }
            _ => {}
        }
    }
    differences
}

/// Every host on every listener of its site, asked on this machine.
fn targets(config: &Config) -> Vec<(Url, SocketAddr)> {
    let mut targets = Vec::new();
    for site in &config.sites {
        let listeners = config
            .listeners
            .iter()
            .filter(|listener| site.listeners.contains(&listener.name));
        for listener in listeners {
            let scheme = match listener.protocol {
                Protocol::Http => "http",
                Protocol::Https => "https",
            };
            let port = listener.address.port();
            for host in site.hosts.iter().filter(|host| !host.contains('*')) {
                if let Ok(url) = Url::parse(&format!("{scheme}://{host}:{port}/")) {
                    targets.push((url, here(listener.address)));
                }
            }
        }
    }
    targets
}

/// The address to reach a listener that waits on every address.
fn here(mut address: SocketAddr) -> SocketAddr {
    if address.ip().is_unspecified() {
        address.set_ip(match address {
            SocketAddr::V4(_) => [127, 0, 0, 1].into(),
            SocketAddr::V6(_) => std::net::Ipv6Addr::LOCALHOST.into(),
        });
    }
    address
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(host: &str) -> Url {
        Url::parse(&format!("http://{host}/")).unwrap()
    }

    #[test]
    fn only_hosts_that_answered_before_count() {
        let before = vec![
            (url("a.example"), Ok(200)),
            (url("b.example"), Ok(200)),
            (url("c.example"), Err("refused".into())),
            (url("d.example"), Ok(404)),
        ];
        let after = vec![
            (url("a.example"), Ok(200)),
            (url("b.example"), Err("refused".into())),
            (url("c.example"), Err("refused".into())),
            (url("d.example"), Ok(200)),
        ];
        assert_eq!(
            worse(&before, &after),
            [
                "http://b.example/: 200 before, now refused",
                "http://d.example/: 404 before, now 200",
            ]
        );
    }

    #[test]
    fn listeners_on_every_address_are_asked_here() {
        assert_eq!(
            here("0.0.0.0:80".parse().unwrap()),
            "127.0.0.1:80".parse().unwrap()
        );
        assert_eq!(
            here("[::]:443".parse().unwrap()),
            "[::1]:443".parse().unwrap()
        );
        assert_eq!(
            here("192.0.2.1:80".parse().unwrap()),
            "192.0.2.1:80".parse().unwrap()
        );
    }
}
