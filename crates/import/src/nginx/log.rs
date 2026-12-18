//! Translates `access_log` and `error_log`. Programs such as fail2ban read these files, so a
//! site whose log 3lisx cannot write does not become active.

use std::collections::{BTreeMap, HashMap};

use elisx_config::{Log, LogFormat};

use super::{
    Context,
    scope::{Place, Scope},
};
use crate::{Level::Differs, directive::Directive, output::new_name};

/// The only directory for logs that the service may write to.
const DIRECTORY: &str = "/var/log/3lisx";

/// NGINX uses this file without being told to.
const DEFAULT: &str = "/var/log/nginx/access.log";

const COMBINED: &str = "$remote_addr - $remote_user [$time_local] \"$request\" $status \
                        $body_bytes_sent \"$http_referer\" \"$http_user_agent\"";

#[derive(Default)]
pub struct Files {
    formats: HashMap<String, String>,
    /// The new names of all files, by the old ones.
    names: BTreeMap<(String, LogFormat), String>,
}

impl Files {
    /// Remembers `log_format name 'text' 'more text'`.
    pub fn define_format(&mut self, setting: &Directive) {
        let text = setting.arguments.iter().skip(1);
        let text = text.filter(|part| !part.starts_with("escape="));
        let text = text.map(String::as_str).collect();
        self.formats.insert(setting.argument(0).into(), text);
    }

    fn log(&mut self, old: &str, format: LogFormat) -> Log {
        let name = old.rsplit('/').next().unwrap_or_default();
        let name = name.strip_suffix(".log").unwrap_or(name);
        let used: Vec<String> = self.names.values().cloned().collect();
        let names = self.names.entry((old.into(), format));
        let name = names.or_insert_with(|| new_name(name, used.iter().map(String::as_str)));
        Log {
            format,
            file: Some(format!("{DIRECTORY}/{name}.log")),
            hosts: Vec::new(),
        }
    }
}

/// What counts for all servers without an `access_log` of their own.
pub fn set_default(context: &mut Context, http: &Directive, scope: &mut Scope) {
    if scope.access_logs.is_some() {
        return;
    }
    if is_mentioned(http) {
        scope.access_logs = Some(vec![context.logs.log(DEFAULT, LogFormat::Combined)]);
    } else {
        let message = "NGINX writes access.log without being told to, 3lisx writes JSON to its \
                       standard output, see [[log]] in docs/ARCHITECTURE.md#logs";
        context.notes.add(Differs, http, message);
    }
}

fn is_mentioned(block: &Directive) -> bool {
    let mut settings = block.children().iter();
    settings.any(|setting| setting.name == "access_log" || is_mentioned(setting))
}

pub fn apply(context: &mut Context, scope: &mut Scope, setting: &Directive, place: Place) {
    let is_access = setting.name == "access_log";
    let log = match is_access {
        true => access_log(context, setting),
        false => error_log(context, setting),
    };
    match log {
        Err(message) => scope.doubt(context, setting, message),
        Ok(Some(_)) if place == Place::Location => {
            scope.doubt(context, setting, "3lisx only has logs for whole sites");
        }
        Ok(None) if place == Place::Location => {
            let message = "requests are logged like all others of the site";
            context.notes.add(Differs, setting, message);
        }
        Ok(log) => {
            let message = match log.as_ref().and_then(|log| log.file.as_ref()) {
                Some(file) => format!("is now {file}, tell the programs that read it"),
                None => "without any [[log]], 3lisx logs to its standard output".into(),
            };
            context.notes.add(Differs, setting, message);
            let logs = match is_access {
                true => scope.access_logs.get_or_insert_default(),
                false => &mut scope.error_logs,
            };
            logs.extend(log);
        }
    }
}

/// `None` if nothing is logged.
fn access_log(context: &mut Context, setting: &Directive) -> Result<Option<Log>, &'static str> {
    let target = setting.argument(0);
    if ["off", "/dev/null"].contains(&target) {
        return Ok(None);
    }
    let options = setting.arguments.iter().skip(1).map(String::as_str);
    for option in options {
        match option.split_once('=').map_or(option, |(name, _)| name) {
            "buffer" | "flush" => {}
            "gzip" => return Err("3lisx does not compress its logs"),
            "if" => {
                let message = "conditions are not possible, so all requests are logged";
                context.notes.add(Differs, setting, message);
            }
            format => check_format(context, setting, format)?,
        }
    }
    check_target(target)?;
    if target == "/dev/stdout" {
        return Ok(Some(Log {
            format: LogFormat::Combined,
            file: None,
            hosts: Vec::new(),
        }));
    }
    Ok(Some(context.logs.log(target, LogFormat::Combined)))
}

fn check_format(
    context: &mut Context,
    setting: &Directive,
    format: &str,
) -> Result<(), &'static str> {
    let text = match format {
        "combined" => COMBINED,
        _ => context.logs.formats.get(format).map_or("", String::as_str),
    };
    let more = text.strip_prefix(COMBINED);
    let more = more.ok_or("3lisx cannot write this format, only \"combined\"")?;
    if !more.is_empty() {
        let message = "the lines end after the user agent, because 3lisx writes \"combined\"";
        context.notes.add(Differs, setting, message);
    }
    Ok(())
}

fn error_log(context: &mut Context, setting: &Directive) -> Result<Option<Log>, &'static str> {
    let target = setting.argument(0);
    if target == "stderr" || target.starts_with("/dev/") || target.starts_with("memory:") {
        return Ok(None);
    }
    check_target(target)?;
    let message = "only contains requests above a limit and failed TLS handshakes, 3lisx writes \
                   the rest to its standard output";
    context.notes.add(Differs, setting, message);
    Ok(Some(context.logs.log(target, LogFormat::Errors)))
}

fn check_target(target: &str) -> Result<(), &'static str> {
    if target.starts_with("syslog:") {
        return Err("3lisx does not send its log to syslog");
    }
    if target.contains('$') {
        return Err("variables are not possible in the name of a log");
    }
    Ok(())
}
