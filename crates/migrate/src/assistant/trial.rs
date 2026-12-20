//! A trial of 3lisx next to the old server: every listener on its port plus 10000, so 80
//! becomes 10080 and 443 becomes 10443. Runs as a temporary unit with the user of the
//! service, its sandbox and its own state, so that it changes nothing of the real one.

use std::{
    env, fs,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    path::Path,
    process::Command,
};

use elisx_config::replace_file;

use super::CONFIG_MODE;

pub const FILE: &str = "/etc/3lisx/config.trial.toml";
const UNIT: &str = "3lisx-trial";
const STATE: &str = "/var/lib/3lisx-trial";
pub const SHIFT: u16 = 10000;

/// The trial gets the same rights as the service, from the same file.
const SERVICE: &str = include_str!("../../../../packaging/3lisx.service");
/// What the trial has to have for itself, or does not need.
const NOT_SHARED: [&str; 8] = [
    "ExecStart",
    "ExecReload",
    "ReadWritePaths",
    "Restart",
    "RestartSec",
    "RuntimeDirectory",
    "StateDirectory",
    "TimeoutStopSec",
];

/// Who can reach the trial.
#[derive(Clone, Copy, PartialEq)]
pub enum Reach {
    ThisMachine,
    /// As many as reach the listeners of the configuration.
    Everybody,
}

/// The configuration with every listener moved by `SHIFT`, and without its logs: programs
/// that read them must not count the requests of the trial.
pub fn shifted(text: &str, reach: Reach) -> Result<String, String> {
    let mut in_listener = false;
    let mut in_log = false;
    let mut lines = Vec::new();
    for line in text.lines() {
        if line.starts_with('[') {
            in_listener = line.trim() == "[[listener]]";
            in_log = line.trim() == "[[log]]";
        }
        if in_log {
            continue;
        }
        let address = line
            .strip_prefix("address = \"")
            .and_then(|rest| rest.strip_suffix('"'));
        match address {
            Some(address) if in_listener => {
                let mut address: SocketAddr = address
                    .parse()
                    .map_err(|_| format!("cannot read the listener address {address}"))?;
                let port = address.port().checked_add(SHIFT).ok_or(format!(
                    "port {} cannot be moved by {SHIFT}",
                    address.port()
                ))?;
                address.set_port(port);
                if reach == Reach::ThisMachine {
                    address.set_ip(match address {
                        SocketAddr::V4(_) => Ipv4Addr::LOCALHOST.into(),
                        SocketAddr::V6(_) => Ipv6Addr::LOCALHOST.into(),
                    });
                }
                lines.push(format!("address = \"{address}\""));
            }
            _ => lines.push(line.to_owned()),
        }
    }
    Ok(lines.join("\n") + "\n")
}

/// The settings of the service that the trial shares, as `Name=value`.
fn sandbox() -> impl Iterator<Item = &'static str> {
    let lines = SERVICE.lines().skip_while(|line| *line != "[Service]");
    let lines = lines.skip(1).take_while(|line| !line.starts_with('['));
    lines.filter(|line| {
        let name = line.split_once('=').map(|(name, _)| name);
        !line.starts_with('#') && name.is_some_and(|name| !NOT_SHARED.contains(&name))
    })
}

pub fn start(text: &str) -> Result<(), String> {
    replace_file(Path::new(FILE), text.as_bytes(), CONFIG_MODE)
        .map_err(|e| format!("cannot write {FILE}: {e}"))?;
    // Both programs are installed side by side.
    let program = env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("3lisx");
    let status = Command::new("systemd-run")
        .args([
            "--quiet",
            "--collect",
            "--unit",
            UNIT,
            "--property=RuntimeDirectory=3lisx-trial",
            "--property=StateDirectory=3lisx-trial",
        ])
        .args(sandbox().map(|setting| format!("--property={setting}")))
        .arg(program)
        .args(["run", FILE])
        .status();
    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => Err(format!("systemd-run could not start {UNIT}")),
        Err(e) => Err(format!("cannot run systemd-run: {e}")),
    }
}

/// Removes everything of the trial, also after a failed start.
pub fn stop() {
    let _ = Command::new("systemctl").args(["stop", UNIT]).status();
    let _ = fs::remove_file(FILE);
    let _ = fs::remove_dir_all(STATE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listeners_are_moved() {
        let text = "version = 1\n\n[[listener]]\nname = \"http\"\naddress = \"0.0.0.0:80\"\n\
            protocol = \"http\"\n\n[[listener]]\nname = \"https\"\naddress = \"[::]:443\"\n\n\
            [[log]]\nfile = \"/var/log/3lisx/access.log\"\n\n\
            [[upstream]]\nname = \"app\"\naddress = \"127.0.0.1:8080\"\n";
        let here = shifted(text, Reach::ThisMachine).unwrap();
        assert!(here.contains("address = \"127.0.0.1:10080\""));
        assert!(here.contains("address = \"[::1]:10443\""));
        assert!(!here.contains("0.0.0.0") && !here.contains("[::]"));
        let moved = shifted(text, Reach::Everybody).unwrap();
        assert!(moved.contains("address = \"0.0.0.0:10080\""));
        assert!(moved.contains("address = \"[::]:10443\""));
        assert!(moved.contains("address = \"127.0.0.1:8080\""));
        assert!(!moved.contains("log"));
        let too_high = "[[listener]]\naddress = \"0.0.0.0:60000\"\n";
        assert!(shifted(too_high, Reach::ThisMachine).is_err());
    }

    #[test]
    fn the_sandbox_is_that_of_the_service() {
        let shared: Vec<&str> = sandbox().collect();
        for setting in [
            "User=elisx",
            "NoNewPrivileges=yes",
            "ProtectSystem=strict",
            "CapabilityBoundingSet=CAP_NET_BIND_SERVICE",
            "SystemCallFilter=~@privileged @resources",
            "MemoryMax=2G",
        ] {
            assert!(shared.contains(&setting), "{setting}");
        }
        // A new setting of the service belongs to the trial, unless it is listed.
        let settings = SERVICE.lines().filter(|line| {
            line.split_once('=')
                .is_some_and(|(name, _)| NOT_SHARED.contains(&name))
        });
        assert_eq!(settings.count(), NOT_SHARED.len());
        assert!(!shared.iter().any(|setting| setting.contains("/etc/3lisx")));
    }
}
