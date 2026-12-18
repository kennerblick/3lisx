//! A trial of 3lisx next to the old server: every listener on its port plus 10000, so 80
//! becomes 10080 and 443 becomes 10443. Runs as a temporary unit with the user of the
//! service and its own state, so that it changes nothing of the real one.

use std::{env, fs, net::SocketAddr, process::Command};

pub const FILE: &str = "/etc/3lisx/config.trial.toml";
const UNIT: &str = "3lisx-trial";
const STATE: &str = "/var/lib/3lisx-trial";
pub const SHIFT: u16 = 10000;

/// The configuration with every listener moved by `SHIFT`, and without its logs: programs
/// that read them must not count the requests of the trial.
pub fn shifted(text: &str) -> Result<String, String> {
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
                lines.push(format!("address = \"{address}\""));
            }
            _ => lines.push(line.to_owned()),
        }
    }
    Ok(lines.join("\n") + "\n")
}

pub fn start(text: &str) -> Result<(), String> {
    fs::write(FILE, text).map_err(|e| format!("cannot write {FILE}: {e}"))?;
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
            "--property=User=elisx",
            "--property=RuntimeDirectory=3lisx-trial",
            "--property=StateDirectory=3lisx-trial",
        ])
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
        let moved = shifted(text).unwrap();
        assert!(moved.contains("address = \"0.0.0.0:10080\""));
        assert!(moved.contains("address = \"[::]:10443\""));
        assert!(moved.contains("address = \"127.0.0.1:8080\""));
        assert!(!moved.contains("log"));
        assert!(shifted("[[listener]]\naddress = \"0.0.0.0:60000\"\n").is_err());
    }
}
