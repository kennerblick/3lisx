//! `bind`: where visitors connect, and which certificate they get.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    path::Path,
};

use super::{
    Context, Place,
    known::{explain, parameters},
    proxy::Proxy,
};
use crate::{
    Level::{Differs, LeftOut},
    certificate::certificate_for,
    directive::Directive,
};

/// What HAProxy keeps next to a certificate.
const COMPANIONS: &str = "dhparam issuer key ocsp sctl";

pub struct Bind<'a> {
    pub line: &'a Directive,
    pub sockets: Vec<SocketAddr>,
    pub is_https: bool,
    /// Files and directories.
    certificates: Vec<&'a str>,
    lists: Vec<&'a str>,
    asks_for_certificates: bool,
}

/// Those of a proxy that 3lisx can have, too.
pub fn collect<'a>(context: &mut Context, proxy: &Proxy<'a>) -> Vec<Bind<'a>> {
    let mut binds = Vec::new();
    for rule in proxy.named("bind") {
        match read(context, rule.line) {
            Ok(bind) => binds.push(bind),
            Err(message) => context.notes.add(LeftOut, rule.line, message),
        }
    }
    binds
}

fn read<'a>(context: &mut Context, line: &'a Directive) -> Result<Bind<'a>, &'static str> {
    let words = line.arguments.get(1..).unwrap_or_default();
    let words = parameters(words);
    let is_v6only = words.contains(&("v6only", ""));
    let mut bind = Bind {
        line,
        sockets: Vec::new(),
        is_https: false,
        certificates: Vec::new(),
        lists: Vec::new(),
        asks_for_certificates: false,
    };
    for (name, value) in words {
        match name {
            "ssl" => bind.is_https = true,
            "crt" | "default-crt" => bind.certificates.push(value),
            "crt-list" => bind.lists.push(value),
            "verify" => bind.asks_for_certificates = value != "none",
            "accept-proxy" | "accept-netscaler-cip" => {
                return Err("3lisx does not understand the PROXY protocol");
            }
            _ => explain(&mut context.notes, line, "bind", name)?,
        }
    }
    for address in line.argument(0).split(',') {
        if address.starts_with("quic") {
            let message = "3lisx does not offer HTTP/3";
            context.notes.add(Differs, line, message);
            continue;
        }
        bind.sockets.extend(sockets(address, is_v6only)?);
    }
    Ok(bind)
}

fn sockets(address: &str, is_v6only: bool) -> Result<Vec<SocketAddr>, &'static str> {
    const MESSAGE: &str = "only addresses of this system with a single port are possible";
    let address = match address.split_once('@') {
        Some(("ipv4" | "ipv6" | "tcp" | "tcp4" | "tcp6", address)) => address,
        Some(_) => return Err(MESSAGE),
        None => address,
    };
    let (ip, port) = address.rsplit_once(':').ok_or(MESSAGE)?;
    let port = port.parse::<u16>().ok().filter(|port| *port > 0);
    let port = port.ok_or(MESSAGE)?;
    let ip = match ip.trim_start_matches('[').trim_end_matches(']') {
        "" | "*" => Ipv4Addr::UNSPECIFIED.into(),
        ip => ip.parse::<IpAddr>().map_err(|_| MESSAGE)?,
    };
    let mut sockets = vec![SocketAddr::new(ip, port)];
    // Usually, this also means all addresses of IPv4.
    if ip == Ipv6Addr::UNSPECIFIED && !is_v6only {
        sockets.push((Ipv4Addr::UNSPECIFIED, port).into());
    }
    Ok(sockets)
}

/// The name of the certificate for a host.
pub fn certificate(context: &mut Context, place: &Place) -> Result<String, String> {
    let bind = place.bind;
    if bind.asks_for_certificates {
        return Err("3lisx cannot ask visitors for a certificate".into());
    }
    let mut files = Vec::new();
    for list in &bind.lists {
        let lines = context.lines(bind.line, list);
        let lines = lines.ok_or("the list of certificates is missing")?;
        for line in lines.iter() {
            match listed(line, place) {
                Some(Listed::ForHost(path)) => return use_file(context, path),
                Some(Listed::Open(path)) => files.push(path.to_owned()),
                Some(Listed::Refused) => {
                    return Err("only certificates without own settings are possible".into());
                }
                None => {}
            }
        }
    }
    files.extend(bind.certificates.iter().map(|path| (*path).to_owned()));
    let mut found = Vec::new();
    for file in files {
        let path = absolute(context, file.trim_end_matches('/'))?;
        match context.disk.below(&path) {
            Ok(inner) if inner != [""] => {
                let names = inner.iter().filter(|name| is_certificate(name));
                found.extend(names.map(|name| format!("{path}/{name}")));
            }
            Err(message) if file.ends_with('/') => return Err(message),
            // It can also be missing here, because the import runs on another system.
            _ => found.push(path),
        }
    }
    let path = match &found[..] {
        [] => return Err("HTTPS needs a certificate, and there is none for this host".into()),
        [only] => only,
        several => {
            let mut several = several.iter();
            let message = "the names of the files do not say which certificate is for this host";
            several
                .find(|path| is_named(path, &place.host))
                .ok_or(message)?
        }
    };
    use_file(context, path)
}

fn absolute(context: &Context, path: &str) -> Result<String, String> {
    if path.starts_with('@') {
        return Err("only certificates from files are possible".into());
    }
    let path = context.certificate_directory.join(path);
    Ok(path.display().to_string())
}

/// The chain and the key are often in the same file.
fn use_file(context: &mut Context, path: &str) -> Result<String, String> {
    let path = absolute(context, path)?;
    let file = Path::new(&path);
    let name = file.file_stem().unwrap_or_default().to_string_lossy();
    let keys = [
        format!("{path}.key"),
        file.with_extension("key").display().to_string(),
    ];
    let mut keys = keys.into_iter();
    let key = keys.find(|key| context.exists(key));
    let key = key.unwrap_or_else(|| path.clone());
    let certificates = &mut context.certificates;
    Ok(certificate_for(
        certificates,
        &name,
        Some(path.clone()),
        Some(key),
    ))
}

fn is_certificate(name: &str) -> bool {
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    let mut companions = COMPANIONS.split_whitespace();
    !name.starts_with('.') && !name.contains('/') && companions.all(|known| known != ending)
}

/// Whether a file such as `a.example.pem` belongs to the host.
fn is_named(path: &str, host: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default().to_lowercase();
    let is = |host: &str| {
        let rest = name.strip_prefix(host);
        rest.is_some_and(|rest| ["", ".pem", ".crt", ".cer"].contains(&rest))
    };
    let parent = host.split_once('.').map_or("", |(_, parent)| parent);
    let wildcards = ["*", "_", "wildcard"].map(|start| format!("{start}.{parent}"));
    is(host) || wildcards.iter().any(|name| is(name))
}

enum Listed<'l> {
    ForHost(&'l str),
    /// Only its content says for which hosts it is.
    Open(&'l str),
    Refused,
}

/// A line of a `crt-list`: `<file> [<settings>] <names>`. `None` if it is for other hosts.
fn listed<'l>(line: &'l str, place: &Place) -> Option<Listed<'l>> {
    let (path, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let (settings, names) = match rest.trim().strip_prefix('[') {
        Some(rest) => rest.split_once(']').unwrap_or((rest, "")),
        None => ("", rest),
    };
    let mut names = names.split_whitespace().peekable();
    let is_open = names.peek().is_none();
    let is_host = |name: &str| {
        name.eq_ignore_ascii_case(&place.host) || {
            let parent = place.host.split_once('.').map(|(_, parent)| parent);
            name.strip_prefix("*.") == parent
        }
    };
    if !is_open && !names.any(is_host) {
        return None;
    }
    Some(match settings.contains("verify") {
        true => Listed::Refused,
        false if is_open => Listed::Open(path),
        false => Listed::ForHost(path),
    })
}
