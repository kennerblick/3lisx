use std::collections::BTreeMap;

use elisx_config::{Log, RequestLimit};

use super::{Context, known, log, login::Question};
use crate::{
    Level::{Differs, LeftOut},
    directive::Directive,
    route::is_only_from_backends,
};

/// Without an entry, NGINX accepts bodies of 1 MiB.
const DEFAULT_MAX_BODY_MIB: u32 = 1;

/// Only taken over for whole sites.
const FOR_SITES: [&str; 4] = [
    "add_header",
    "client_max_body_size",
    "limit_req",
    "proxy_hide_header",
];

/// What backends get from 3lisx in any case.
pub const REQUESTED_HOST: [&str; 4] = [
    "$host",
    "$host$is_request_port$request_port",
    "$host:$server_port",
    "$http_host",
];

const PER_ADDRESS: [&str; 2] = ["$binary_remote_addr", "$remote_addr"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Outside of any server.
    Outer,
    Server,
    /// The only one of its server, so its settings count for the whole site.
    OnlyLocation,
    Location,
}

/// The settings of a block, including those that it inherits.
#[derive(Clone)]
pub struct Scope {
    pub root: Option<String>,
    /// Whether the backend gets the host that the visitor asked for.
    pub keeps_host: bool,
    /// `None` if there is no limit.
    pub max_body_mib: Option<u32>,
    pub limit: Option<RequestLimit>,
    added_headers: BTreeMap<String, String>,
    hidden_headers: BTreeMap<String, String>,
    pub chain: Option<String>,
    pub key: Option<String>,
    /// What keeps visitors out, by kind.
    protection: BTreeMap<&'static str, bool>,
    pub login: Question,
    /// The start pages of directories.
    pub index: Vec<String>,
    /// Each `fastcgi_param`.
    pub script_parameters: Vec<Directive>,
    /// `None` if nothing is said about it.
    pub access_logs: Option<Vec<Log>>,
    pub error_logs: Vec<Log>,
    /// Why the block cannot be used without somebody looking at it.
    pub doubts: Vec<String>,
}

impl Default for Scope {
    fn default() -> Self {
        Self {
            root: None,
            keeps_host: false,
            max_body_mib: Some(DEFAULT_MAX_BODY_MIB),
            limit: None,
            added_headers: BTreeMap::new(),
            hidden_headers: BTreeMap::new(),
            chain: None,
            key: None,
            protection: BTreeMap::new(),
            login: Question::default(),
            index: vec!["index.html".into()],
            script_parameters: Vec::new(),
            access_logs: None,
            error_logs: Vec::new(),
            doubts: Vec::new(),
        }
    }
}

impl Scope {
    /// The scope of an inner block. Lists are only inherited if it has no entry of its own.
    pub fn enter<'a>(
        &self,
        context: &mut Context,
        settings: impl Iterator<Item = &'a Directive> + Clone,
        place: Place,
    ) -> Self {
        let mut scope = self.clone();
        for setting in settings.clone() {
            match setting.name.as_str() {
                "add_header" => scope.added_headers.clear(),
                "proxy_hide_header" => scope.hidden_headers.clear(),
                "proxy_set_header" => {
                    scope.keeps_host = false;
                    scope.login.identity.clear();
                }
                "auth_request_set" => scope.login.answers.clear(),
                "error_page" => scope.login.page = None,
                "fastcgi_param" => scope.script_parameters.clear(),
                "limit_req" => scope.limit = None,
                "access_log" => scope.access_logs = None,
                "error_log" => scope.error_logs.clear(),
                "ssl_certificate" => scope.chain = None,
                "ssl_certificate_key" => scope.key = None,
                "allow" | "deny" => _ = scope.protection.remove("addresses"),
                _ => {}
            }
        }
        // Other settings can use these variables before they are defined.
        for setting in settings.clone().filter(|s| s.name == "auth_request_set") {
            scope.login.define(setting);
        }
        for setting in settings {
            scope.apply(context, setting, place);
        }
        scope
    }

    pub fn is_protected(&self) -> bool {
        self.protection.values().any(|active| *active)
    }

    /// Those of the site. An empty value removes a header.
    pub fn headers(&self) -> BTreeMap<String, String> {
        let mut headers = self.hidden_headers.clone();
        headers.retain(|hidden, _| !contains(&self.added_headers, hidden));
        headers.extend(self.added_headers.clone());
        headers
    }

    /// Every setting either has an effect here or gets a note.
    pub fn apply(&mut self, context: &mut Context, setting: &Directive, place: Place) {
        let name = setting.name.as_str();
        let value = setting.argument(0);
        if place == Place::Location && FOR_SITES.contains(&name) {
            let message = match name {
                "limit_req" => "missing here, add a limit to the route by hand if it is needed",
                _ => "only possible for a whole site, so it is missing here",
            };
            context.notes.add(Differs, setting, message);
            return;
        }
        match name {
            "root" => self.set_root(context, setting),
            "index" => self.index.clone_from(&setting.arguments),
            "fastcgi_param" => self.script_parameters.push(setting.clone()),
            "proxy_set_header" => self.set_backend_header(context, setting),
            "add_header" => self.add_header(context, setting),
            "proxy_hide_header" => {
                if !contains(&self.hidden_headers, value) {
                    self.hidden_headers.insert(value.into(), String::new());
                }
            }
            "client_max_body_size" => self.set_body_limit(context, setting),
            "limit_req" => self.limit = request_limit(context, setting),
            "access_log" | "error_log" => log::apply(context, self, setting, place),
            "ssl_certificate" => set_file(context, setting, &mut self.chain),
            "ssl_certificate_key" => set_file(context, setting, &mut self.key),
            "auth_basic" => self.protect(context, setting, "password", value != "off"),
            "auth_request" => self.login.setting = (value != "off").then(|| setting.clone()),
            "auth_request_set" => {}
            "error_page" if setting.has("401") => self.login.page = Some(setting.clone()),
            "ssl_verify_client" => self.protect(context, setting, "certificate", value != "off"),
            "internal" => self.protect(context, setting, "internal", true),
            "deny" => self.protect(context, setting, "addresses", true),
            _ => match known::find(name) {
                Some((level, message)) => context.notes.add(level, setting, message),
                None => self.doubt(context, setting, "3lisx has nothing that corresponds to it"),
            },
        }
    }

    /// The block cannot be used without somebody looking at it.
    pub fn doubt(&mut self, context: &mut Context, setting: &Directive, message: &str) {
        self.doubts.push(context.notes.doubt(setting, message));
    }

    fn protect(
        &mut self,
        context: &mut Context,
        setting: &Directive,
        kind: &'static str,
        active: bool,
    ) {
        self.protection.insert(kind, active);
        if active {
            let message = "3lisx cannot keep visitors out, so what this protects is left out";
            context.notes.add(LeftOut, setting, message);
        }
    }

    fn set_root(&mut self, context: &mut Context, setting: &Directive) {
        let directory = setting.argument(0);
        self.root = is_fixed_path(directory).then(|| directory.to_owned());
        if self.root.is_none() {
            let message = "only absolute directories without variables are possible";
            context.notes.add(LeftOut, setting, message);
        }
    }

    fn set_backend_header(&mut self, context: &mut Context, setting: &Directive) {
        let (name, value) = (setting.argument(0), setting.argument(1));
        if self.login.is_identity(name, value) {
            self.login.identity.push(setting.clone());
            return;
        }
        let message = match (name.to_ascii_lowercase().as_str(), value) {
            ("host", value) if REQUESTED_HOST.contains(&value) => {
                self.keeps_host = true;
                return;
            }
            ("host", _) => {
                // Says the same as the note for a missing header.
                self.keeps_host = true;
                "the backend gets the host that the visitor asked for"
            }
            ("x-forwarded-for", "$proxy_add_x_forwarded_for" | "$remote_addr")
            | ("x-real-ip", "$remote_addr")
            | ("x-forwarded-proto", "$scheme")
            | ("x-forwarded-host", "$host" | "$http_host")
            | ("upgrade", "$http_upgrade")
            | ("connection", _) => return,
            ("x-forwarded-for" | "x-forwarded-proto" | "x-forwarded-host" | "x-real-ip", _) => {
                "3lisx sets this header itself, from the connection of the visitor"
            }
            ("forwarded" | "x-forwarded-port" | "x-forwarded-prefix" | "upgrade", _) => {
                "the backend does not get this header"
            }
            ("accept-encoding", "") => "the backend may send compressed responses",
            _ => {
                let message = "the backend would not get this header from 3lisx, but could get a \
                               forged one from visitors";
                return self.doubt(context, setting, message);
            }
        };
        context.notes.add(Differs, setting, message);
    }

    fn add_header(&mut self, context: &mut Context, setting: &Directive) {
        let (name, value) = (setting.argument(0), setting.argument(1));
        let message = if value.contains('$') {
            "variables are not possible, so the header is missing"
        } else if is_only_from_backends(name) {
            "3lisx would replace the headers of the backend, so this one is missing"
        } else if contains(&self.added_headers, name) {
            "a header can only have one value, so this one is missing"
        } else {
            self.added_headers.insert(name.into(), value.trim().into());
            "counts for all responses and replaces the header of the backend"
        };
        context.notes.add(Differs, setting, message);
    }

    fn set_body_limit(&mut self, context: &mut Context, setting: &Directive) {
        let Some(bytes) = bytes(setting.argument(0)) else {
            return self.doubt(context, setting, "this is not a size");
        };
        let mib = bytes.div_ceil(1 << 20);
        let limit = u32::try_from(mib).unwrap_or(u32::MAX);
        self.max_body_mib = (limit > 0).then_some(limit);
        if bytes == 0 {
            let message = "there always is a limit, without an entry it is 100 MiB";
            context.notes.add(Differs, setting, message);
        } else if bytes % (1 << 20) != 0 {
            context
                .notes
                .add(Differs, setting, "rounded up to whole MiB");
        }
    }
}

pub fn is_fixed_path(path: &str) -> bool {
    path.starts_with('/') && !path.contains('$')
}

/// Upper and lower case are the same in names of headers.
fn contains(headers: &BTreeMap<String, String>, name: &str) -> bool {
    headers.keys().any(|known| known.eq_ignore_ascii_case(name))
}

fn set_file(context: &mut Context, setting: &Directive, file: &mut Option<String>) {
    let name = setting.argument(0);
    if name.contains(['$', ':']) {
        context
            .notes
            .add(LeftOut, setting, "only files are possible");
    } else if file.is_some() {
        let message = "a site has one certificate, so only the first one is used";
        context.notes.add(Differs, setting, message);
    } else {
        *file = Some(name.into());
    }
}

/// `10m` and similar.
fn bytes(text: &str) -> Option<u64> {
    let digits = text.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let shift = match text[digits.len()..].to_ascii_lowercase().as_str() {
        "" => 0,
        "k" => 10,
        "m" => 20,
        "g" => 30,
        _ => return None,
    };
    digits.parse::<u64>().ok()?.checked_mul(1 << shift)
}

/// Remembers the rate of `limit_req_zone key zone=name:size rate=10r/s`.
pub fn define_rate(context: &mut Context, zone: &Directive) {
    let name = zone.option("zone").unwrap_or_default();
    let name = name.split(':').next().unwrap_or_default();
    let rate = match PER_ADDRESS.contains(&zone.argument(0)) {
        true => zone.option("rate").and_then(per_second),
        false => None,
    };
    let message = match rate {
        Some((_, true)) => None,
        Some((_, false)) => Some("rounded up to whole requests per second"),
        None => Some("only the number of requests per second and address can be limited"),
    };
    if let Some(message) = message {
        context.notes.add(Differs, zone, message);
    }
    if let Some((rate, _)) = rate {
        context.rates.insert(name.into(), rate);
    }
}

/// The rounded number and whether it is exact.
fn per_second(rate: &str) -> Option<(u32, bool)> {
    let (number, unit) = rate.split_once("r/")?;
    let number = number.parse::<u32>().ok().filter(|number| *number > 0)?;
    match unit {
        "s" => Some((number, true)),
        "m" => Some((number.div_ceil(60), number % 60 == 0)),
        _ => None,
    }
}

fn request_limit(context: &mut Context, setting: &Directive) -> Option<RequestLimit> {
    let zone = setting.option("zone").unwrap_or_default();
    let rate = context.rates.get(zone).copied();
    let message = match rate {
        Some(_) => "counts for each site on its own, and requests are refused instead of delayed",
        None => "there is no limit for requests now",
    };
    context.notes.add(Differs, setting, message);
    let waiting = setting.option("burst").and_then(|burst| burst.parse().ok());
    Some(RequestLimit {
        requests_per_second: rate?,
        burst: waiting.unwrap_or(0u32).saturating_add(1),
    })
}
