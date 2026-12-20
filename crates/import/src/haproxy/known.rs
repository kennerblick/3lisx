//! Settings that can be missing in the result without opening anything. Everything that is
//! not here is unknown, and then it is left out with all that depends on it.

use crate::{
    Level::{self, Differs, LeftOut, NotNeeded},
    directive::Directive,
    note::{KEY_EXCHANGE, Notes},
};

pub const UNKNOWN: &str = "3lisx has nothing that corresponds to it";

/// Where a setting can stand, a level, a message, and the names separated by spaces.
type Group = (&'static str, Level, &'static str, &'static str);

const ITSELF: &str = "3lisx decides this itself";
const ONLY_FOR_RULES: &str = "only counts where a condition uses it, and every condition that 3lisx cannot check has its \
     own note";
const LOG: &str = "3lisx writes its log as JSON to its standard output";
const LIMITS: &str = "the time limits of 3lisx are fixed, see docs/ARCHITECTURE.md#limits";
const NO_COMPRESSION: &str = "3lisx does not compress answers";
const NO_CACHE: &str = "3lisx has no cache";
const SHARED: &str =
    "3lisx sends requests to all servers in turn, so visitors do not stay at the same one";
const ALGORITHMS: &str = "3lisx only uses strong algorithms, see tls_profile";
const CONNECTION_ADDRESS: &str = "3lisx only knows the address of the connection, so behind another proxy the log, the limits \
     and X-Forwarded-For contain the address of that proxy";

const GROUPS: &[Group] = &[
    (
        "section",
        NotNeeded,
        "only counts where a rule asks for a password, and what this protects is left out",
        "userlist",
    ),
    (
        "section",
        NotNeeded,
        "only counts where something else uses it, and that has its own note",
        "acme cache crt-store fcgi-app healthcheck http-errors log-forward log-profile mailers \
         peers resolvers ring traces",
    ),
    (
        "section",
        LeftOut,
        "3lisx does not start other programs",
        "program",
    ),
    (
        "",
        NotNeeded,
        ITSELF,
        "backlog clitcpka-cnt clitcpka-idle clitcpka-intvl description disabled enabled fullconn \
         guid hash-preserve-affinity http-reuse id max-keep-alive-queue max-session-srv-conns \
         retries retry-on srvtcpka-cnt srvtcpka-idle srvtcpka-intvl",
    ),
    ("", Differs, LIMITS, "timeout"),
    (
        "",
        Differs,
        LOG,
        "capture email-alert error-log-format log log-format log-format-sd log-steps log-tag \
         unique-id-format",
    ),
    (
        "",
        Differs,
        SHARED,
        "balance cookie dynamic-cookie-key force-persist hash-balance-factor hash-type \
         ignore-persist load-server-state-from-file persist stick",
    ),
    (
        "",
        Differs,
        "3lisx shows its own pages for errors",
        "errorfile errorfiles errorloc errorloc302 errorloc303 http-error",
    ),
    ("", Differs, NO_COMPRESSION, "compression"),
    (
        "",
        Differs,
        "3lisx has limits for the connections and requests of each visitor, see \
         docs/ARCHITECTURE.md#limits",
        "maxconn rate-limit",
    ),
    ("", NotNeeded, ONLY_FOR_RULES, "declare monitor stick-table"),
    (
        "",
        Differs,
        "the system chooses the address for connections to backends",
        "source",
    ),
    (
        "option",
        NotNeeded,
        ITSELF,
        "abortonclose accept-unsafe-violations-in-http-request \
         accept-unsafe-violations-in-http-response allbackups clitcpka contstats \
         disable-h2-upgrade h1-case-adjust-bogus-client h1-case-adjust-bogus-server \
         http-buffer-request http-drop-request-trailers http-drop-response-trailers \
         http-ignore-probes http-keep-alive http-no-delay http-pretend-keepalive \
         http-server-close httpclose idle-close-on-response independent-streams nolinger \
         redispatch socket-stats splice-auto splice-request splice-response srvtcpka \
         tcp-smart-accept tcp-smart-connect tcpka use-small-buffers",
    ),
    (
        "option",
        Differs,
        LOG,
        "dontlog-normal dontlognull httplog httpslog log-health-checks \
         log-separate-errors logasap tcplog",
    ),
    ("option", Differs, SHARED, "persist prefer-last-server"),
    (
        "option",
        Differs,
        "3lisx only checks servers with HTTP, see [upstream.check]",
        "external-check ldap-check mysql-check pgsql-check redis-check smtpchk spop-check \
         ssl-hello-chk tcp-check",
    ),
    (
        "http-request",
        NotNeeded,
        ONLY_FOR_RULES,
        "add-acl capture del-acl del-map sc-add-gpc sc-inc-gpc sc-inc-gpc0 sc-inc-gpc1 sc-set-gpt \
         sc-set-gpt0 set-map set-var set-var-fmt track-sc0 track-sc1 track-sc2 unset-var",
    ),
    (
        "http-request",
        NotNeeded,
        ITSELF,
        "disable-l7-retry early-hint set-bc-mark set-bc-tos set-fc-mark set-fc-tos set-mark \
         set-nice set-priority-class set-priority-offset set-retries set-timeout set-tos \
         strict-mode wait-for-body wait-for-handshake",
    ),
    ("http-request", Differs, LOG, "do-log set-log-level"),
    ("http-request", Differs, NO_CACHE, "cache-use"),
    (
        "http-request",
        Differs,
        CONNECTION_ADDRESS,
        "set-src set-src-port",
    ),
    (
        "http-request",
        Differs,
        "3lisx does not limit the speed of answers",
        "set-bandwidth-limit",
    ),
    (
        "http-response",
        NotNeeded,
        ONLY_FOR_RULES,
        "add-acl capture del-acl del-map sc-add-gpc sc-inc-gpc sc-inc-gpc0 sc-inc-gpc1 sc-set-gpt \
         sc-set-gpt0 set-map set-var set-var-fmt track-sc0 track-sc1 track-sc2 unset-var",
    ),
    (
        "http-response",
        NotNeeded,
        ITSELF,
        "allow set-fc-mark set-fc-tos set-mark set-nice set-timeout set-tos strict-mode \
         wait-for-body",
    ),
    ("http-response", Differs, LOG, "do-log set-log-level"),
    ("http-response", Differs, NO_CACHE, "cache-store"),
    (
        "http-response",
        Differs,
        "3lisx does not limit the speed of answers",
        "set-bandwidth-limit",
    ),
    (
        "http-response",
        Differs,
        "3lisx passes on what the backend answers, so this change is missing",
        "replace-header replace-value set-status",
    ),
    (
        "tcp-request",
        NotNeeded,
        ONLY_FOR_RULES,
        "accept capture inspect-delay sc-add-gpc sc-inc-gpc sc-inc-gpc0 sc-inc-gpc1 sc-set-gpt \
         sc-set-gpt0 set-var set-var-fmt track-sc0 track-sc1 track-sc2 unset-var",
    ),
    (
        "tcp-request",
        NotNeeded,
        ITSELF,
        "set-fc-mark set-fc-tos set-mark set-nice set-tos",
    ),
    (
        "tcp-request",
        Differs,
        CONNECTION_ADDRESS,
        "set-src set-src-port",
    ),
    ("tcp-request", Differs, LOG, "do-log set-log-level"),
    (
        "filter",
        Differs,
        NO_COMPRESSION,
        "comp-req comp-res compression",
    ),
    ("filter", Differs, NO_CACHE, "cache"),
    (
        "filter",
        Differs,
        "3lisx does not limit the speed of answers",
        "bwlim-in bwlim-out",
    ),
    ("filter", NotNeeded, ITSELF, "trace"),
    (
        "bind",
        NotNeeded,
        ITSELF,
        "allow-0rtt backlog defer-accept expose-fd expose-via-agent gid group guid-prefix id \
         idle-ping label level maxconn mode mss name nice ocsp-update process proto \
         severity-output shards tcp-ss tcp-ut tfo thread tls-ticket-keys transparent uid user \
         v4v6 v6only",
    ),
    (
        "bind",
        NotNeeded,
        "3lisx always offers HTTP/1.1 and HTTP/2 over HTTPS",
        "alpn no-alpn npn",
    ),
    (
        "bind",
        Differs,
        ALGORITHMS,
        "ciphers ciphersuites client-sigalgs dhparam force-tlsv12 force-tlsv13 \
         no-sslv3 no-tls-tickets no-tlsv10 no-tlsv11 no-tlsv12 no-tlsv13 \
         prefer-client-ciphers sigalgs ssl-max-ver ssl-min-ver tls-tickets",
    ),
    ("bind", Differs, KEY_EXCHANGE, "curves ecdhe"),
    (
        "bind",
        NotNeeded,
        "3lisx always refuses connections without a known name",
        "strict-sni",
    ),
    (
        "bind",
        NotNeeded,
        "only counts where visitors need a certificate, and that is left out",
        "ca-ignore-err ca-file ca-sign-file ca-sign-pass ca-verify-file crl-file crt-ignore-err \
         no-ca-names",
    ),
    (
        "server",
        NotNeeded,
        ITSELF,
        "agent-addr agent-check agent-inter agent-port agent-send allow-0rtt check-reuse-pool \
         check-ssl error-limit fall guid hash-key id idle-ping init-addr init-state \
         log-bufsize log-proto max-reuse maxqueue minconn no-agent-check no-check-ssl \
         no-ssl-reuse no-tfo non-stick observe on-error on-marked-down on-marked-up \
         pool-conn-name pool-low-conn pool-max-conn pool-purge-delay resolve-net resolve-opts \
         resolve-prefer resolvers rise shard slowstart ssl-reuse strict-maxconn tcp-md5sig \
         tcp-ut tfo track ws",
    ),
    ("server", Differs, SHARED, "cookie weight"),
    (
        "server",
        Differs,
        "3lisx limits the requests to all servers together, see max_requests in \
         docs/ARCHITECTURE.md#limits",
        "maxconn",
    ),
    (
        "server",
        Differs,
        "the system chooses the address for connections to backends",
        "interface source usesrc",
    ),
    (
        "server",
        Differs,
        "3lisx checks servers at the address to which it sends requests",
        "addr check-alpn check-proto check-sni port",
    ),
    (
        "server",
        NotNeeded,
        "3lisx chooses the protocol and the name for the backend itself",
        "alpn no-alpn npn sni sni-auto no-sni-auto check-sni-auto no-check-sni-auto",
    ),
    (
        "server",
        Differs,
        ALGORITHMS,
        "ciphers ciphersuites client-sigalgs curves force-tlsv12 force-tlsv13 no-sslv3 \
         no-tls-tickets no-tlsv10 no-tlsv11 no-tlsv12 no-tlsv13 sigalgs ssl-max-ver ssl-min-ver \
         tls-tickets",
    ),
    (
        "server",
        Differs,
        "3lisx uses the certificate authorities that this system trusts",
        "ca-file crl-file verify verifyhost",
    ),
];

/// Adds a note about a setting, or returns that it is unknown.
pub fn explain(
    notes: &mut Notes,
    line: &Directive,
    place: &str,
    name: &str,
) -> Result<(), &'static str> {
    let contains = |names: &str| names.split_whitespace().any(|known| known == name);
    let mut groups = GROUPS.iter();
    let group = groups.find(|(known, _, _, names)| *known == place && contains(names));
    let (_, level, message, _) = group.ok_or(UNKNOWN)?;
    notes.add_for_all(*level, line, message);
    Ok(())
}

/// Parameters of `bind` and `server` that are followed by a value.
const WITH_VALUE: &str = "addr agent-addr agent-inter agent-port agent-send alpn backlog \
                          ca-file ca-ignore-err ca-sign-file ca-sign-pass ca-verify-file \
                          check-alpn check-proto check-sni ciphers ciphersuites client-sigalgs \
                          cookie crl-file crt crt-ignore-err crt-list curves default-crt \
                          dhparam downinter ecdhe error-limit expose-fd fall fastinter gid \
                          group guid guid-prefix hash-key id idle-ping init-addr init-state \
                          inter interface label level log-bufsize log-proto max-reuse maxconn \
                          maxqueue minconn mode mss name namespace nice npn observe \
                          ocsp-update on-error on-marked-down on-marked-up pool-conn-name \
                          pool-low-conn pool-max-conn pool-purge-delay port process proto \
                          redir resolve-net resolve-opts resolve-prefer resolvers rise \
                          severity-output shard shards sigalgs slowstart sni socks4 source \
                          ssl-max-ver ssl-min-ver tcp-md5sig tcp-ut thread tls-ticket-keys \
                          track uid user usesrc verify verifyhost weight ws";

/// Splits parameters into names and values. Those without a value get an empty one.
pub fn parameters(words: &[String]) -> Vec<(&str, &str)> {
    let mut words = words.iter().map(String::as_str);
    let mut result = Vec::new();
    while let Some(name) = words.next() {
        let has_value = WITH_VALUE.split_whitespace().any(|known| known == name);
        let value = has_value.then(|| words.next()).flatten();
        result.push((name, value.unwrap_or("")));
    }
    result
}
