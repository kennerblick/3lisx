use super::parser::Directive;

const REDIRECTS: [&str; 5] = ["301", "302", "303", "307", "308"];

pub const ALWAYS_TEMPORARY: &str = "redirects are always temporary (status 307)";

/// What is known about the requests of a server.
pub struct Origin {
    /// `None` if it speaks both.
    pub scheme: Option<&'static str>,
    pub uses_usual_ports: bool,
    pub first_host: String,
}

/// How a block answers without looking any further.
pub enum Reply {
    Redirect(String),
    /// A status, perhaps with a text.
    Status,
}

impl Origin {
    /// The effect of `return`.
    pub fn reply(&self, setting: &Directive) -> Result<Reply, &'static str> {
        match &setting.arguments[..] {
            [target] if target.parse::<u16>().is_err() => self.redirect(target),
            [status, target] if REDIRECTS.contains(&status.as_str()) => self.redirect(target),
            _ => Ok(Reply::Status),
        }
    }

    /// The effect of `rewrite`, if it redirects everything.
    pub fn rewrite(&self, setting: &Directive) -> Result<Reply, &'static str> {
        const MESSAGE: &str = "paths cannot be changed, except by a redirect of all of them";
        let [pattern, target, flag @ ..] = &setting.arguments[..] else {
            return Err(MESSAGE);
        };
        let is_address = ["http://", "https://", "$scheme://"]
            .iter()
            .any(|start| target.starts_with(start));
        if !is_address && flag != ["permanent"] && flag != ["redirect"] {
            return Err(MESSAGE);
        }
        // A question mark at the end keeps NGINX from adding the query.
        match (pattern.as_str(), target.strip_suffix('?')) {
            ("^" | "^.*$" | ".*" | "^/", Some(target)) => self.redirect(target),
            ("^(.*)$" | "^(.*)" | "(.*)", None) if target.ends_with("$1") => {
                self.redirect(&target.replace("$1", "$request_uri"))
            }
            ("^/(.*)$" | "^/(.*)", None) if target.ends_with("/$1") => {
                self.redirect(&target.replace("/$1", "$request_uri"))
            }
            _ => Err(MESSAGE),
        }
    }

    fn redirect(&self, target: &str) -> Result<Reply, &'static str> {
        let target = self.expand(target)?;
        if !target.starts_with('/') {
            return Ok(Reply::Redirect(target));
        }
        match self.scheme {
            Some(scheme) if self.uses_usual_ports => {
                Ok(Reply::Redirect(format!("{scheme}://{{host}}{target}")))
            }
            _ => Err("only a complete address is possible as the target"),
        }
    }

    /// Replaces the variables of NGINX by those of 3lisx.
    fn expand(&self, target: &str) -> Result<String, &'static str> {
        const MESSAGE: &str = "only $host, $server_name, $scheme and $request_uri are possible";
        let mut result = String::new();
        let mut rest = target;
        while let Some((before, after)) = rest.split_once('$') {
            result += literal(before)?;
            let (variable, after) = match after.strip_prefix('{') {
                Some(after) => after.split_once('}').ok_or(MESSAGE)?,
                None => {
                    let is_part = |c: char| c.is_ascii_alphanumeric() || c == '_';
                    after.split_at(after.find(|c| !is_part(c)).unwrap_or(after.len()))
                }
            };
            rest = after;
            result += match variable {
                "host" => "{host}",
                "http_host" if self.uses_usual_ports => "{host}",
                "http_host" => return Err("$http_host contains a port, {host} does not"),
                "request_uri" => "{uri}",
                "server_name" => &self.first_host,
                "scheme" => {
                    let message = "$scheme is not possible for HTTP and HTTPS at the same time";
                    self.scheme.ok_or(message)?
                }
                "uri" => {
                    rest = rest.strip_prefix("$is_args$args").ok_or(MESSAGE)?;
                    "{uri}"
                }
                _ => return Err(MESSAGE),
            };
        }
        Ok(result + literal(rest)?)
    }
}

/// Braces mean something else in 3lisx.
fn literal(text: &str) -> Result<&str, &'static str> {
    match text.contains(['{', '}']) {
        true => Err("braces are not possible in the target"),
        false => Ok(text),
    }
}
