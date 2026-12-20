//! Settings that can be missing in the result without opening anything. Everything that
//! is in no list is unknown, and then the router that depends on it is left out.

use super::tree::Node;
use crate::{
    Level::{self, Differs, LeftOut, NotNeeded},
    note::{KEY_EXCHANGE, Notes, Place},
    route::ALWAYS_TEMPORARY,
};

/// The names are separated by spaces, and `*` stands for a name that somebody chose.
type Group = (Level, &'static str, &'static str);

const GROUPS: &[Group] = &[
    (
        NotNeeded,
        "3lisx decides this itself",
        "core entrypoints.*.allowacmebypass entrypoints.*.http.encodequerysemicolons \
         entrypoints.*.http.maxheaderbytes entrypoints.*.http.maxheadervaluecount \
         entrypoints.*.http.sanitizepath entrypoints.*.http2 entrypoints.*.reuseport global \
         http.middlewares.*.buffering.disablerequestbuffer \
         http.middlewares.*.buffering.disableresponsebuffer \
         http.middlewares.*.buffering.memrequestbodybytes \
         http.middlewares.*.buffering.memresponsebodybytes \
         http.services.*.loadbalancer.responseforwarding tls.certificates.*.stores",
    ),
    (
        NotNeeded,
        "nothing that 3lisx can serve uses it",
        "certificatesresolvers.* http.middlewares.* http.services.* tls.options.*",
    ),
    (
        NotNeeded,
        "the command only reads the files that it gets",
        "configfile providers.docker providers.file providers.swarm",
    ),
    (
        NotNeeded,
        "only matters to Traefik",
        "docker swarm providers.docker.endpoint providers.docker.watch",
    ),
    (
        NotNeeded,
        "a certificate is for the hosts of its site",
        "entrypoints.*.http.tls.domains http.routers.*.tls.domains",
    ),
    (
        NotNeeded,
        "3lisx also proves over port 80 that it serves a domain",
        "certificatesresolvers.*.acme.httpchallenge",
    ),
    (
        NotNeeded,
        "3lisx obtains its own certificates and keeps them in its own directory",
        "certificatesresolvers.*.acme.storage",
    ),
    (
        Differs,
        "3lisx proves over port 80 that it serves a domain, so the authority must be able to \
         reach that port",
        "certificatesresolvers.*.acme.dnschallenge certificatesresolvers.*.acme.tlschallenge",
    ),
    (
        Differs,
        "the authority does not get an address from 3lisx",
        "certificatesresolvers.*.acme.email",
    ),
    (
        Differs,
        "3lisx decides this itself",
        "certificatesresolvers.*.acme.certificatesduration \
         certificatesresolvers.*.acme.keytype certificatesresolvers.*.acme.preferredchain",
    ),
    (
        Differs,
        ALWAYS_TEMPORARY,
        "http.middlewares.*.redirectregex.permanent http.middlewares.*.redirectscheme.permanent",
    ),
    (
        Differs,
        "this redirect always comes first",
        "entrypoints.*.http.redirections.entrypoint.priority",
    ),
    (
        Differs,
        "3lisx writes its log as JSON to its standard output",
        "accesslog log entrypoints.*.observability http.routers.*.observability tracing",
    ),
    (
        Differs,
        "3lisx has its own, see docs/ARCHITECTURE.md",
        "api metrics ping",
    ),
    (
        Differs,
        "the time limits of 3lisx are fixed, see docs/ARCHITECTURE.md#limits",
        "entrypoints.*.transport entrypoints.*.udp http.routers.*.respondingtimeouts",
    ),
    (
        Differs,
        "3lisx only knows the address of the connection, so behind another proxy the log, the \
         limits and X-Forwarded-For contain the address of that proxy",
        "entrypoints.*.forwardedheaders http.middlewares.*.headers.hostsproxyheaders \
         http.middlewares.*.headers.sslproxyheaders",
    ),
    (Differs, "HTTP/3 is not supported", "entrypoints.*.http3"),
    (
        Differs,
        "3lisx has its own rules for unusual characters and names",
        "entrypoints.*.http.aliasheadersstrategy entrypoints.*.http.encodedcharacters",
    ),
    (
        Differs,
        "certificates of backends are always verified with the authorities of the system, and \
         backends get none",
        "http.serverstransports serverstransport http.services.*.loadbalancer.serverstransport",
    ),
    (
        Differs,
        "servers are used in turn, so a visitor does not stay with one",
        "http.services.*.loadbalancer.sticky http.services.*.loadbalancer.strategy",
    ),
    (
        Differs,
        "a server is skipped for 10 seconds if no connection is possible",
        "http.services.*.loadbalancer.passivehealthcheck",
    ),
    (
        Differs,
        "all servers get the same share",
        "http.services.*.loadbalancer.servers.*.weight",
    ),
    (
        Differs,
        "the check is a GET request without special headers to the address of the server",
        "http.services.*.loadbalancer.healthcheck.followredirects \
         http.services.*.loadbalancer.healthcheck.headers \
         http.services.*.loadbalancer.healthcheck.hostname \
         http.services.*.loadbalancer.healthcheck.method \
         http.services.*.loadbalancer.healthcheck.port \
         http.services.*.loadbalancer.healthcheck.scheme \
         http.services.*.loadbalancer.healthcheck.timeout \
         http.services.*.loadbalancer.healthcheck.unhealthyinterval",
    ),
    (
        Differs,
        "responses have no size limit, and failed requests are not repeated",
        "http.middlewares.*.buffering.maxresponsebodybytes \
         http.middlewares.*.buffering.retryexpression",
    ),
    (
        Differs,
        "the limit counts for the address of the connection",
        "http.middlewares.*.ratelimit.redis http.middlewares.*.ratelimit.sourcecriterion",
    ),
    (
        Differs,
        "3lisx only uses strong algorithms, see tls_profile",
        "tls.options.*.alpnprotocols tls.options.*.ciphersuites \
         tls.options.*.disablesessiontickets tls.options.*.maxversion tls.options.*.minversion \
         tls.options.*.preferserverciphersuites tls.options.*.snistrict",
    ),
    (Differs, KEY_EXCHANGE, "tls.options.*.curvepreferences"),
    (
        Differs,
        "other sites are not allowed to read the responses, unless the backend permits it",
        "http.middlewares.*.headers.accesscontrolallowcredentials \
         http.middlewares.*.headers.accesscontrolallowheaders \
         http.middlewares.*.headers.accesscontrolallowmethods \
         http.middlewares.*.headers.accesscontrolalloworiginlist \
         http.middlewares.*.headers.accesscontrolalloworiginlistregex \
         http.middlewares.*.headers.accesscontrolexposeheaders \
         http.middlewares.*.headers.accesscontrolmaxage \
         http.middlewares.*.headers.addvaryheader",
    ),
    (
        Differs,
        "this header is missing",
        "http.middlewares.*.headers.publickey",
    ),
    (LeftOut, "3lisx only serves websites", "tcp udp"),
    (
        LeftOut,
        "only files of Traefik and Compose are read",
        "providers.*",
    ),
];

pub fn find(setting: &str) -> Option<(Level, &'static str)> {
    let setting = setting.to_ascii_lowercase().replace('[', ".[");
    let setting = setting.trim_start_matches("traefik.");
    let setting = setting.trim_start_matches("--");
    let fits = |pattern: &str| {
        let is_same = |(known, name): (&str, &str)| known == "*" || known == name;
        pattern.split('.').count() == setting.split('.').count()
            && pattern.split('.').zip(setting.split('.')).all(is_same)
    };
    let mut groups = GROUPS.iter();
    let group = groups.find(|(_, _, names)| names.split_whitespace().any(fits));
    group.map(|(level, message, _)| (*level, *message))
}

/// The first setting inside that is neither translated nor harmless.
pub fn refuse_unknown<'a>(node: &'a Node, translated: &[&str]) -> Option<&'a Node> {
    let is_known = |name: &str, node: &Node| {
        translated.iter().any(|t| t.eq_ignore_ascii_case(name)) || find(node.path()).is_some()
    };
    let mut entries = node.entries().iter();
    entries.find_map(|(name, node)| (!is_known(name, node)).then_some(node))
}

/// Adds a note to everything that the import has not looked at.
pub fn explain_rest(notes: &mut Notes, node: &Node) {
    for inner in node.elements() {
        if inner.is_used() {
            explain_rest(notes, inner);
            continue;
        }
        let unknown = (LeftOut, "3lisx has nothing that corresponds to it");
        let (level, message) = find(inner.setting()).unwrap_or(unknown);
        notes.add(level, inner, message);
    }
}
