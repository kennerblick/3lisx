use serde::Serialize;

/// What a finding means for a move to 3lisx. The order is the order of the report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// Does not work with 3lisx as it is.
    Obstacle,
    /// Works, but differs or needs a setting.
    Note,
    Supported,
}

/// How sure the survey can be from outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Certainty {
    Certain,
    Likely,
    Hint,
}

#[derive(Debug, Serialize)]
pub struct Rule {
    pub id: &'static str,
    pub kind: Kind,
    pub certainty: Certainty,
    pub title: &'static str,
    pub meaning: &'static str,
}

const fn rule(
    id: &'static str,
    kind: Kind,
    certainty: Certainty,
    title: &'static str,
    meaning: &'static str,
) -> Rule {
    Rule {
        id,
        kind,
        certainty,
        title,
        meaning,
    }
}

use Certainty::{Certain, Hint, Likely};
use Kind::{Note, Obstacle, Supported};

pub static CLIENT_CERTIFICATE: Rule = rule(
    "client-certificate",
    Obstacle,
    Certain,
    "Client certificates",
    "The site asks visitors for a certificate. 3lisx does not.",
);
pub static PHP: Rule = rule(
    "php",
    Note,
    Likely,
    "PHP",
    "3lisx runs scripts through FastCGI (docs/ARCHITECTURE.md#php). It does not support paths \
     that go on after a script, nor a script that answers for all missing files, as WordPress \
     needs it for readable addresses.",
);
pub static SERVER_LOGIN: Rule = rule(
    "server-login",
    Obstacle,
    Certain,
    "Login by the web server",
    "3lisx has no passwords for sites. The application has to ask for them, or the old \
     server stays behind 3lisx for these paths.",
);
pub static REWRITES: Rule = rule(
    "rewrites",
    Note,
    Hint,
    "Redirects to other paths",
    "The old server may change addresses with patterns. 3lisx redirects by prefix only; \
     `3lisx-migrate import` shows which rules it cannot translate.",
);
pub static HTTP3: Rule = rule(
    "http3",
    Note,
    Certain,
    "HTTP/3",
    "3lisx has no HTTP/3 yet. Browsers use HTTP/2 instead, nothing breaks.",
);
pub static SERVER_ERRORS: Rule = rule(
    "server-errors",
    Note,
    Certain,
    "Server errors",
    "These pages fail on the old server already.",
);
pub static COOKIES: Rule = rule(
    "cookies",
    Note,
    Certain,
    "Cookies",
    "Answers that set cookies are never kept in the cache of 3lisx.",
);
pub static WEBSOCKET: Rule = rule(
    "websocket",
    Supported,
    Likely,
    "WebSocket",
    "3lisx forwards WebSocket connections.",
);
pub static EVENTS: Rule = rule(
    "events",
    Supported,
    Certain,
    "Server-sent events",
    "3lisx forwards them as they arrive.",
);
pub static CACHEABLE: Rule = rule(
    "cacheable",
    Supported,
    Certain,
    "Answers marked for caching",
    "With `cache = true`, 3lisx keeps them in memory (ADR-0032).",
);
pub static COMPRESSED: Rule = rule(
    "compressed",
    Supported,
    Certain,
    "Compressed answers",
    "3lisx compresses text files itself, answers of backends with `compress_backend = true`.",
);
