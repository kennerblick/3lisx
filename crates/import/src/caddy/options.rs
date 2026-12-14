use std::net::{IpAddr, Ipv4Addr};

use super::known;
use crate::{directive::Directive, note::Notes};

/// The global options, as far as they matter for sites.
pub struct Options {
    pub http_port: u16,
    pub https_port: u16,
    pub addresses: Vec<IpAddr>,
    pub redirects_to_https: bool,
    /// Whether Caddy obtains certificates at all.
    pub has_certificates: bool,
    /// Whether it issues all certificates itself.
    pub uses_own_authority: bool,
    pub authority: Option<String>,
    /// Why no site must become active without somebody looking at it.
    pub doubts: Vec<String>,
}

impl Options {
    pub fn collect(notes: &mut Notes, settings: &[Directive]) -> Self {
        let mut options = Self {
            http_port: 80,
            https_port: 443,
            addresses: vec![Ipv4Addr::UNSPECIFIED.into()],
            redirects_to_https: true,
            has_certificates: true,
            uses_own_authority: false,
            authority: None,
            doubts: Vec::new(),
        };
        for setting in settings {
            if let Err(message) = options.apply(notes, setting) {
                options.doubts.push(notes.doubt(setting, message));
            }
        }
        options
    }

    fn apply(&mut self, notes: &mut Notes, setting: &Directive) -> Result<(), &'static str> {
        let value = setting.argument(0);
        let port = || value.parse().map_err(|_| "this is not a port");
        match setting.name.as_str() {
            "http_port" => self.http_port = port()?,
            "https_port" => self.https_port = port()?,
            "default_bind" => self.addresses = addresses(setting)?,
            "local_certs" => self.uses_own_authority = true,
            "acme_ca" => self.authority = Some(value.into()),
            "auto_https" => match value {
                "off" => {
                    self.redirects_to_https = false;
                    self.has_certificates = false;
                }
                "disable_redirects" => self.redirects_to_https = false,
                "disable_certs" => self.has_certificates = false,
                "ignore_loaded_certs" => {}
                _ => return Err(known::UNKNOWN),
            },
            "order" => {
                let message = "only the usual order of the directives is known";
                return Err(message);
            }
            "servers" => {
                for inner in setting.children() {
                    let (level, message) = known::find("servers", &inner.name)?;
                    notes.add(level, inner, message);
                }
            }
            name => {
                let (level, message) = known::find("global", name)?;
                notes.add(level, setting, message);
            }
        }
        Ok(())
    }
}

/// Those of `bind` and `default_bind`.
pub fn addresses(setting: &Directive) -> Result<Vec<IpAddr>, &'static str> {
    let address = |text: &String| match text.as_str() {
        "localhost" => Ok(Ipv4Addr::LOCALHOST.into()),
        text => {
            let text = text.trim_start_matches('[').trim_end_matches(']');
            text.parse().map_err(|_| "only IP addresses are possible")
        }
    };
    let addresses: Result<Vec<IpAddr>, _> = setting.arguments.iter().map(address).collect();
    match addresses {
        Ok(addresses) if addresses.is_empty() => Err("an address is missing"),
        addresses => addresses,
    }
}

/// An address of a site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    /// `None` if it stands for all hosts.
    pub host: Option<String>,
    pub port: u16,
    pub is_https: bool,
}

impl Address {
    /// `None` if 3lisx cannot use it.
    pub fn parse(text: &str, options: &Options) -> Option<Self> {
        let (scheme, rest) = match text.split_once("://") {
            Some((scheme @ ("http" | "https"), rest)) => (Some(scheme), rest),
            Some(_) => return None,
            None => (None, text),
        };
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        let (host, port) = match rest.rsplit_once(':') {
            Some((host, port)) => (host, Some(port.parse::<u16>().ok().filter(|p| *p > 0)?)),
            None => (rest, None),
        };
        // Paths and IPv6 addresses are no names of hosts.
        if host.contains(['/', ':', '[', '{']) {
            return None;
        }
        let usual_port = match scheme {
            Some("http") => options.http_port,
            _ => options.https_port,
        };
        let port = port.unwrap_or(usual_port);
        let is_https = match scheme {
            Some(scheme) => scheme == "https",
            None => port == options.https_port || (port != options.http_port && !host.is_empty()),
        };
        Some(Self {
            host: (!host.is_empty()).then(|| host.to_ascii_lowercase()),
            port,
            is_https,
        })
    }
}

/// Whether nobody but Caddy itself can issue a certificate for the host.
pub fn is_local(host: &str) -> bool {
    let local = ["localhost", "local", "internal", "home.arpa"];
    let has_end = |end: &&str| {
        host.strip_suffix(*end)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    };
    local.iter().any(has_end) || host.parse::<IpAddr>().is_ok()
}
