//! Translates `fastcgi_pass`. Scripts must see the same as before, so everything that 3lisx
//! does not tell them is refused.

use super::{Context, location::Matcher, scope::Scope};
use crate::{Level::Differs, directive::Directive, route::Action};

/// What 3lisx tells a script, with the values that mean the same in NGINX.
const SENT: &[(&str, &[&str])] = &[
    ("CONTENT_LENGTH", &["$content_length"]),
    ("CONTENT_TYPE", &["$content_type"]),
    ("DOCUMENT_ROOT", &["$document_root", "$realpath_root"]),
    (
        "DOCUMENT_URI",
        &["$document_uri", "$uri", "$fastcgi_script_name"],
    ),
    ("GATEWAY_INTERFACE", &["CGI/1.1"]),
    ("HTTPS", &["$https"]),
    (
        "HTTP_HOST",
        &["$host", "$http_host", "$host$is_request_port$request_port"],
    ),
    ("HTTP_PROXY", &[""]),
    // Always empty, because only paths that end with the script are translated.
    ("PATH_INFO", &["$path_info", "$fastcgi_path_info"]),
    (
        "PATH_TRANSLATED",
        &[
            "$document_root$path_info",
            "$document_root$fastcgi_path_info",
        ],
    ),
    ("QUERY_STRING", &["$query_string", "$args"]),
    ("REDIRECT_STATUS", &["200"]),
    ("REMOTE_ADDR", &["$remote_addr"]),
    ("REQUEST_METHOD", &["$request_method"]),
    ("REQUEST_SCHEME", &["$scheme"]),
    ("REQUEST_URI", &["$request_uri"]),
    ("SCRIPT_FILENAME", &SCRIPT),
    ("SCRIPT_NAME", &["$fastcgi_script_name"]),
    ("SERVER_NAME", &["$host"]),
    ("SERVER_PORT", &["$server_port"]),
    ("SERVER_PROTOCOL", &["$server_protocol"]),
];

/// These are missing or have other values, but rarely matter.
const DIFFERENT: [(&str, &str); 5] = [
    ("REMOTE_PORT", "$remote_port"),
    ("REMOTE_USER", "$remote_user"),
    ("SERVER_ADDR", "$server_addr"),
    ("SERVER_NAME", "$server_name"),
    ("SERVER_SOFTWARE", "nginx/$nginx_version"),
];

/// The requested file below the directory of the location.
const SCRIPT: [&str; 4] = [
    "$document_root$fastcgi_script_name",
    "$document_root/$fastcgi_script_name",
    "$realpath_root$fastcgi_script_name",
    "$request_filename",
];

/// A doubt in `scope` means that 3lisx cannot do it.
pub fn translate(
    context: &mut Context,
    pass: &Directive,
    location: &Directive,
    matcher: &Matcher,
    scope: &mut Scope,
) -> Option<Action> {
    let problem = match matcher {
        Matcher::Exact(path) if !path.ends_with('/') => None,
        Matcher::Ending(ending) if !ending.allows_more => None,
        Matcher::Ending(_) => Some("paths that go on after the script are not possible"),
        _ => Some("only possible for a single script or an ending such as \\.php$"),
    };
    let only_existing = |s: &Directive| {
        let names_script = ["$uri", "$fastcgi_script_name"].contains(&s.argument(0));
        names_script && s.arguments.len() == 2 && s.argument(1) == "=404"
    };
    let mut attempts = location.named("try_files");
    let fallback = attempts.find(|s| !only_existing(s));
    let has_alias = location.named("alias").next().is_some();
    if let Some(problem) = problem {
        scope.doubt(context, pass, problem);
    }
    if let Some(fallback) = fallback {
        let message = "a script only answers for its own path";
        scope.doubt(context, fallback, message);
    }
    if has_alias {
        let message = "scripts are only possible with root, not with alias";
        scope.doubt(context, pass, message);
    }
    check_parameters(context, pass, scope);
    let root = scope.root.clone();
    let root = root.filter(|root| !root.trim_matches('/').is_empty());
    if root.is_none() {
        scope.doubt(
            context,
            pass,
            "there is no usable directory for its scripts",
        );
    }
    match context.upstreams.find_fastcgi(pass.argument(0)) {
        Ok(upstream) => Some(Action::Script {
            upstream,
            root: root?,
        }),
        Err(message) => {
            scope.doubt(context, pass, &message);
            None
        }
    }
}

fn check_parameters(context: &mut Context, pass: &Directive, scope: &mut Scope) {
    let parameters = scope.script_parameters.clone();
    let mut names_script = false;
    let mut is_different = false;
    for parameter in &parameters {
        let (name, value) = (parameter.argument(0), parameter.argument(1));
        let mut sent = SENT.iter();
        names_script |= name == "SCRIPT_FILENAME";
        if DIFFERENT.contains(&(name, value)) {
            is_different = true;
        } else if !sent.any(|(known, values)| *known == name && values.contains(&value)) {
            let message = format!("scripts would not get {name:?} with this value");
            scope.doubt(context, parameter, &message);
        }
    }
    if !names_script {
        let message = "without SCRIPT_FILENAME, nobody knows which script is meant";
        scope.doubt(context, pass, message);
    }
    if is_different {
        let message = "scripts get no REMOTE_PORT, REMOTE_USER and SERVER_ADDR, and the \
                       requested host as SERVER_NAME";
        context.notes.add(Differs, pass, message);
    }
}
