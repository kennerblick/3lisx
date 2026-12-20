//! Settings that can be missing in the result without opening anything. Everything that
//! is in no list is unknown, and then it is left out with all that depends on it.

use crate::{
    Level::{self, Differs, LeftOut, NotNeeded},
    note::KEY_EXCHANGE,
    route::COMPRESSION,
};

pub const UNKNOWN: &str = "3lisx has nothing that corresponds to it";

/// The setting around them, a level, a message, and the names separated by spaces.
type Group = (&'static str, Level, &'static str, &'static str);

const VERIFIED: &str = "certificates of backends are always verified with the authorities of the \
                        system, and backends get none";
const PROOF: &str = "3lisx proves over port 80 that it serves a domain, so the authority must be \
                     able to reach that port";
const ITSELF: &str = "3lisx decides this itself";
const LOG: &str = "3lisx writes its log as JSON to its standard output";
const STRONG: &str = "3lisx only uses strong algorithms, see tls_profile";
const TIMES: &str = "the time limits of 3lisx are fixed, see docs/ARCHITECTURE.md#limits";
const TURNS: &str = "servers are used in turn, and a failed one is skipped for 10 seconds";

const GROUPS: &[Group] = &[
    (
        "global",
        NotNeeded,
        ITSELF,
        "admin cert_lifetime events filesystem grace_period key_type ocsp_interval ocsp_stapling \
         on_demand_tls persist_config pki preferred_chains renew_interval renewal_window_ratio \
         shutdown_delay skip_install_trust storage storage_clean_interval tls_automate_names",
    ),
    ("global", Differs, LOG, "debug log"),
    (
        "global",
        Differs,
        "3lisx has its own, see docs/ARCHITECTURE.md",
        "metrics",
    ),
    (
        "global",
        Differs,
        "the authority does not get an address from 3lisx",
        "email",
    ),
    ("global", Differs, PROOF, "acme_dns dns tls_resolvers"),
    (
        "global",
        Differs,
        "connections without a known name are refused, and names are not encrypted",
        "default_sni ech fallback_sni",
    ),
    ("global", LeftOut, "3lisx only serves websites", "layer4"),
    (
        "servers",
        NotNeeded,
        ITSELF,
        "0rtt enable_full_duplex expected_dot_headers expected_underscore_headers \
         keepalive_count keepalive_idle keepalive_interval max_header_size name protocols \
         strict_sni_host",
    ),
    ("servers", Differs, LOG, "log_credentials metrics trace"),
    ("servers", Differs, TIMES, "timeouts"),
    (
        "servers",
        Differs,
        "3lisx only knows the address of the connection, so behind another proxy the log, the \
         limits and X-Forwarded-For contain the address of that proxy",
        "client_ip_headers trusted_proxies trusted_proxies_strict trusted_proxies_unix",
    ),
    (
        "site",
        Differs,
        LOG,
        "log log_append log_level log_name log_skip skip_log tracing",
    ),
    ("site", Differs, TIMES, "timeouts"),
    ("site", Differs, COMPRESSION, "encode"),
    (
        "site",
        Differs,
        "3lisx sends its own short error pages",
        "handle_errors",
    ),
    (
        "site",
        Differs,
        "browsers are not told in advance what they need",
        "push",
    ),
    (
        "site",
        NotNeeded,
        "placeholders are not supported, every place that needs one has its own note",
        "map vars",
    ),
    ("tls", Differs, STRONG, "alpn ciphers key_type protocols"),
    ("tls", Differs, KEY_EXCHANGE, "curves"),
    (
        "tls",
        Differs,
        PROOF,
        "dns dns_challenge_override_domain dns_ttl propagation_delay propagation_timeout \
         resolvers",
    ),
    (
        "tls",
        NotNeeded,
        ITSELF,
        "force_automate insecure_secrets_log on_demand renewal_window_ratio reuse_private_keys",
    ),
    (
        "reverse_proxy",
        Differs,
        TURNS,
        "fail_duration lb_policy lb_retries lb_retry_match lb_try_duration lb_try_interval \
         max_fails unhealthy_latency unhealthy_request_count unhealthy_status",
    ),
    (
        "reverse_proxy",
        Differs,
        "the check is a GET request without special headers to the address of the server",
        "health_body health_fails health_follow_redirects health_headers health_method \
         health_passes health_port health_request_body health_timeout health_upstream",
    ),
    (
        "reverse_proxy",
        NotNeeded,
        ITSELF,
        "flush_interval proxy_status_name request_buffers response_buffers stream_close_delay \
         stream_timeout",
    ),
    (
        "reverse_proxy",
        Differs,
        "X-Forwarded-For only contains the address of the connection",
        "trusted_proxies",
    ),
    (
        "transport",
        NotNeeded,
        ITSELF,
        "compression expect_continue_timeout keepalive keepalive_idle_conns \
         keepalive_idle_conns_per_host keepalive_interval max_conns_per_host \
         max_response_header read_buffer resolvers versions write_buffer",
    ),
    (
        "transport",
        Differs,
        TIMES,
        "dial_fallback_delay dial_timeout read_timeout response_header_timeout write_timeout",
    ),
    (
        "transport",
        Differs,
        VERIFIED,
        "tls tls_client_auth tls_curves tls_except_ports tls_insecure_skip_verify \
         tls_renegotiation tls_server_name tls_timeout tls_trust_pool tls_trusted_ca_certs",
    ),
    (
        "file_server",
        Differs,
        "there are no directory listings",
        "browse",
    ),
    (
        "file_server",
        Differs,
        "files are delivered as they are, under exactly their own address",
        "disable_canonical_uris etag_file_extensions precompressed",
    ),
];

/// What to say about a setting, or that it is unknown.
pub fn find(around: &str, name: &str) -> Result<(Level, &'static str), &'static str> {
    let contains = |names: &str| names.split_whitespace().any(|known| known == name);
    let mut groups = GROUPS.iter();
    let group = groups.find(|(place, _, _, names)| *place == around && contains(names));
    group
        .map(|(_, level, message, _)| (*level, *message))
        .ok_or(UNKNOWN)
}
