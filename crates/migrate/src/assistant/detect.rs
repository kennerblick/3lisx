//! Finds web servers on this machine. Only reads.

use std::{
    path::{Path, PathBuf},
    process::Command,
};

/// A kind of web server that the assistant knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Nginx,
    Apache,
    Caddy,
    Haproxy,
    /// Its files cannot be found reliably, so it is only reported.
    Traefik,
}

impl Kind {
    pub const ALL: [Self; 5] = [
        Self::Nginx,
        Self::Apache,
        Self::Caddy,
        Self::Haproxy,
        Self::Traefik,
    ];

    fn units(self) -> &'static [&'static str] {
        match self {
            Self::Nginx => &["nginx.service"],
            Self::Apache => &["apache2.service", "httpd.service"],
            Self::Caddy => &["caddy.service"],
            Self::Haproxy => &["haproxy.service"],
            Self::Traefik => &["traefik.service"],
        }
    }

    /// Whether this is the unit of a web server.
    pub fn has_unit(name: &str) -> bool {
        Self::ALL.iter().any(|kind| kind.units().contains(&name))
    }

    /// Where distributions put the configuration.
    fn usual_files(self) -> &'static [&'static str] {
        match self {
            Self::Nginx => &["/etc/nginx/nginx.conf"],
            Self::Apache => &["/etc/apache2/apache2.conf", "/etc/httpd/conf/httpd.conf"],
            Self::Caddy => &["/etc/caddy/Caddyfile"],
            Self::Haproxy => &["/etc/haproxy/haproxy.cfg"],
            Self::Traefik => &[],
        }
    }

    /// The option that names the configuration on the command line.
    fn option(self) -> &'static str {
        match self {
            Self::Nginx => "-c",
            Self::Apache | Self::Haproxy => "-f",
            Self::Caddy => "--config",
            Self::Traefik => "--configFile",
        }
    }
}

/// A web server that systemd knows.
#[derive(Debug, PartialEq, Eq)]
pub struct Found {
    pub kind: Kind,
    pub unit: String,
    pub running: bool,
    pub enabled: bool,
    pub config: Option<PathBuf>,
}

pub fn web_servers() -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    for kind in Kind::ALL {
        for unit in kind.units() {
            let output = Command::new("systemctl")
                .args([
                    "show",
                    "--property=Id,LoadState,ActiveState,UnitFileState,ExecStart",
                ])
                .arg(unit)
                .output();
            let Ok(output) = output else { continue };
            let Some(server) = from_unit(kind, unit, &String::from_utf8_lossy(&output.stdout))
            else {
                continue;
            };
            if !found.iter().any(|known| known.unit == server.unit) {
                found.push(server);
            }
        }
    }
    found
}

/// `None` if systemd does not know the unit. An alias is named by the unit it stands for.
fn from_unit(kind: Kind, unit: &str, show: &str) -> Option<Found> {
    let property = |name: &str| {
        show.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
            .unwrap_or_default()
    };
    if property("LoadState") != "loaded" {
        return None;
    }
    let named = argument(property("ExecStart"), kind.option()).map(PathBuf::from);
    let usual = kind.usual_files().iter().map(PathBuf::from);
    let config = named
        .into_iter()
        .chain(usual)
        .find(|file| Path::new(file).is_file());
    Some(Found {
        kind,
        unit: if property("Id").is_empty() {
            unit
        } else {
            property("Id")
        }
        .into(),
        running: property("ActiveState") == "active",
        enabled: property("UnitFileState") == "enabled",
        config,
    })
}

/// The value after an option in `ExecStart`, unless systemd fills it in later.
fn argument<'a>(exec_start: &'a str, option: &str) -> Option<&'a str> {
    let command = exec_start.split("argv[]=").nth(1)?.split(" ;").next()?;
    let mut words = command.split_whitespace();
    words.find(|word| *word == option)?;
    words.next().filter(|value| !value.contains('$'))
}

/// Programs that listen on ports 80 and 443, by port.
pub fn listening() -> Vec<(u16, String)> {
    let output = Command::new("ss")
        .args(["-Hltnp", "sport = :80 or sport = :443"])
        .output();
    output.map_or_else(
        |_| Vec::new(),
        |output| programs(&String::from_utf8_lossy(&output.stdout)),
    )
}

fn programs(ss: &str) -> Vec<(u16, String)> {
    let mut found = Vec::new();
    for line in ss.lines() {
        let mut columns = line.split_whitespace();
        let Some(port) = columns
            .nth(3)
            .and_then(|address| address.rsplit(':').next()?.parse().ok())
        else {
            continue;
        };
        let users = line.split_once("users:(").map_or("", |(_, users)| users);
        for name in users
            .split("(\"")
            .skip(1)
            .filter_map(|user| user.split('"').next())
        {
            let entry = (port, name.to_owned());
            if !found.contains(&entry) {
                found.push(entry);
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_are_understood() {
        let show = "LoadState=loaded\nActiveState=active\nUnitFileState=enabled\n\
            ExecStart={ path=/usr/sbin/nginx ; argv[]=/usr/sbin/nginx -c /tmp/none.conf \
            -g daemon on; ; ignore_errors=no }\n";
        let found = from_unit(Kind::Nginx, "nginx.service", show).unwrap();
        assert!(found.running && found.enabled);
        assert_eq!(found.unit, "nginx.service");

        let alias = "Id=apache2.service\nLoadState=loaded\nActiveState=inactive\n";
        let found = from_unit(Kind::Apache, "httpd.service", alias).unwrap();
        assert_eq!(found.unit, "apache2.service");

        let missing = "LoadState=not-found\nActiveState=inactive\n";
        assert_eq!(from_unit(Kind::Caddy, "caddy.service", missing), None);
    }

    #[test]
    fn the_configuration_is_taken_from_the_command() {
        let start = "{ path=/usr/sbin/haproxy ; argv[]=/usr/sbin/haproxy -Ws -f $CONFIG ; }";
        assert_eq!(argument(start, "-f"), None);
        let start =
            "{ path=/usr/bin/caddy ; argv[]=/usr/bin/caddy run --config /etc/caddy/Caddyfile ; }";
        assert_eq!(argument(start, "--config"), Some("/etc/caddy/Caddyfile"));
        assert_eq!(argument(start, "-c"), None);
    }

    #[test]
    fn listening_programs_are_found() {
        let ss = "LISTEN 0 511 0.0.0.0:80 0.0.0.0:* users:((\"nginx\",pid=7,fd=6),(\"nginx\",pid=8,fd=6))\n\
            LISTEN 0 4096 [::]:443 [::]:* users:((\"docker-proxy\",pid=9,fd=4))\n";
        assert_eq!(
            programs(ss),
            [(80, "nginx".into()), (443, "docker-proxy".into())]
        );
    }
}
