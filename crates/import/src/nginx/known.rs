//! Settings that can be missing in the result without opening anything. Everything that
//! is in no list is unknown, and then the site does not become active.

use crate::{
    Level::{self, Differs, NotNeeded},
    note::KEY_EXCHANGE,
    route::COMPRESSION,
};

/// The names are separated by spaces.
type Group = (Level, &'static str, &'static str);

const GROUPS: &[Group] = &[
    (
        NotNeeded,
        "3lisx decides this itself",
        "absolute_redirect aio aio_write client_body_buffer_size client_body_in_file_only \
         client_body_in_single_buffer client_body_temp_path client_header_buffer_size \
         connection_pool_size daemon default_type directio directio_alignment env events \
         fastcgi_buffer_size fastcgi_buffering fastcgi_buffers fastcgi_busy_buffers_size \
         fastcgi_catch_stderr fastcgi_force_ranges fastcgi_ignore_client_abort fastcgi_index \
         fastcgi_keep_conn fastcgi_limit_rate fastcgi_max_temp_file_size \
         fastcgi_request_buffering fastcgi_send_lowat fastcgi_socket_keepalive \
         fastcgi_split_path_info fastcgi_temp_file_write_size fastcgi_temp_path http2 \
         http2_body_preread_size http2_chunk_size http2_idle_timeout \
         http2_max_concurrent_streams http2_max_field_size http2_max_header_size \
         http2_max_requests http2_recv_buffer_size http2_recv_timeout ignore_invalid_headers \
         keepalive_disable keepalive_min_timeout keepalive_requests keepalive_time \
         large_client_header_buffers lingering_close lingering_time lingering_timeout \
         load_module log_subrequest map_hash_bucket_size map_hash_max_size master_process \
         max_ranges msie_padding msie_refresh open_file_cache open_file_cache_errors \
         open_file_cache_min_uses open_file_cache_valid output_buffers pcre_jit pid \
         port_in_redirect postpone_output proxy_buffer_size proxy_buffering proxy_buffers \
         proxy_busy_buffers_size proxy_headers_hash_bucket_size proxy_headers_hash_max_size \
         proxy_http_version proxy_ignore_client_abort proxy_max_temp_file_size \
         proxy_request_buffering proxy_socket_keepalive proxy_temp_file_write_size \
         proxy_temp_path read_ahead request_pool_size reset_timedout_connection resolver \
         resolver_timeout send_lowat sendfile sendfile_max_chunk server_names_hash_bucket_size \
         server_names_hash_max_size server_tokens subrequest_output_buffer_size tcp_nodelay \
         tcp_nopush thread_pool timer_resolution types types_hash_bucket_size \
         types_hash_max_size user variables_hash_bucket_size variables_hash_max_size \
         worker_aio_requests worker_connections worker_cpu_affinity worker_priority \
         worker_processes worker_rlimit_core worker_rlimit_nofile worker_shutdown_timeout \
         working_directory",
    ),
    (
        NotNeeded,
        "3lisx only uses strong algorithms, see tls_profile",
        "ssl_buffer_size ssl_ciphers ssl_conf_command ssl_dhparam ssl_early_data \
         ssl_prefer_server_ciphers ssl_protocols ssl_reject_handshake ssl_session_cache \
         ssl_session_ticket_key ssl_session_tickets ssl_session_timeout ssl_stapling \
         ssl_stapling_file ssl_stapling_responder ssl_stapling_verify ssl_trusted_certificate",
    ),
    (Differs, KEY_EXCHANGE, "ssl_ecdh_curve"),
    (
        NotNeeded,
        "variables are not supported, every place that needs one has its own note",
        "geo map set set_escape_uri split_clients uninitialized_variable_warn",
    ),
    (
        NotNeeded,
        "only matters for protected locations, which are left out",
        "allow auth_basic_user_file auth_delay satisfy ssl_client_certificate \
         ssl_crl ssl_verify_depth",
    ),
    (
        Differs,
        "3lisx has other settings for its logs, see docs/ARCHITECTURE.md#logs",
        "access_log error_log limit_conn_log_level limit_req_log_level log_format log_not_found \
         open_log_file_cache rewrite_log",
    ),
    (
        Differs,
        COMPRESSION,
        "brotli brotli_comp_level brotli_min_length brotli_static brotli_types gzip gzip_buffers \
         gzip_comp_level gzip_disable gzip_http_version gzip_min_length gzip_proxied gzip_static \
         gzip_types gzip_vary",
    ),
    (
        Differs,
        "responses are not cached",
        "fastcgi_cache fastcgi_cache_background_update fastcgi_cache_bypass fastcgi_cache_key \
         fastcgi_cache_lock fastcgi_cache_lock_age fastcgi_cache_lock_timeout \
         fastcgi_cache_methods fastcgi_cache_min_uses fastcgi_cache_path \
         fastcgi_cache_revalidate fastcgi_cache_use_stale fastcgi_cache_valid fastcgi_no_cache \
         proxy_cache proxy_cache_background_update proxy_cache_bypass proxy_cache_key \
         proxy_cache_lock proxy_cache_lock_age proxy_cache_lock_timeout proxy_cache_methods \
         proxy_cache_min_uses proxy_cache_path proxy_cache_revalidate proxy_cache_use_stale \
         proxy_cache_valid proxy_no_cache proxy_store",
    ),
    (
        Differs,
        "the time limits of 3lisx are fixed, see docs/ARCHITECTURE.md#limits",
        "client_body_timeout client_header_timeout fastcgi_connect_timeout \
         fastcgi_send_timeout keepalive_timeout proxy_connect_timeout \
         proxy_send_timeout send_timeout",
    ),
    (
        Differs,
        "a backend may be silent for 60 seconds before and 75 seconds within an answer, the latter \
         can be changed with idle_seconds, see docs/ARCHITECTURE.md#limits",
        "fastcgi_read_timeout proxy_read_timeout",
    ),
    (
        Differs,
        "3lisx tries the next server only if no connection is possible",
        "fastcgi_next_upstream fastcgi_next_upstream_timeout fastcgi_next_upstream_tries \
         proxy_next_upstream proxy_next_upstream_timeout proxy_next_upstream_tries",
    ),
    (
        Differs,
        "3lisx sends its own short error pages",
        "error_page fastcgi_intercept_errors proxy_intercept_errors recursive_error_pages",
    ),
    (
        Differs,
        "browsers are not told how long to keep files, but can ask whether they changed",
        "etag expires if_modified_since",
    ),
    (
        Differs,
        "there are limits for every client, see connections_per_client and requests_per_client in \
         docs/ARCHITECTURE.md#limits",
        "limit_conn limit_conn_status limit_conn_zone",
    ),
    (
        Differs,
        "requests above the limit get status 429",
        "limit_req_status",
    ),
    (
        Differs,
        "3lisx only knows the address of the connection, so behind another proxy the log, the \
         limits and X-Forwarded-For contain the address of that proxy",
        "real_ip_header real_ip_recursive set_real_ip_from",
    ),
    (
        Differs,
        "there are no directory listings",
        "autoindex autoindex_exact_size autoindex_format autoindex_localtime",
    ),
    (
        Differs,
        "links must be relative and stay below the directory",
        "disable_symlinks",
    ),
    (
        Differs,
        "text files are announced as UTF-8",
        "charset charset_types override_charset source_charset",
    ),
    (
        Differs,
        "headers of the backend are passed on unchanged, but none that begin with X-Accel-",
        "fastcgi_hide_header fastcgi_ignore_headers fastcgi_pass_header proxy_pass_header proxy_redirect",
    ),
    (
        Differs,
        "headers with underscores reach the backend, unless they imitate X-Forwarded-For and its \
         relatives",
        "underscores_in_headers",
    ),
    (
        Differs,
        "certificates of backends are always verified with the authorities of the system, and \
         backends get none",
        "proxy_ssl_certificate proxy_ssl_certificate_key proxy_ssl_ciphers proxy_ssl_name \
         proxy_ssl_protocols proxy_ssl_server_name proxy_ssl_session_reuse \
         proxy_ssl_trusted_certificate proxy_ssl_verify proxy_ssl_verify_depth",
    ),
    (
        Differs,
        "keys with a passphrase cannot be used",
        "ssl_password_file",
    ),
    (
        Differs,
        "HTTP/3 is not supported",
        "http3 http3_hq quic_gso quic_retry",
    ),
];

/// Settings for backends that 3lisx does not know begin like this.
const FOREIGN: [&str; 4] = ["grpc_", "memcached_", "scgi_", "uwsgi_"];

pub fn find(name: &str) -> Option<(Level, &'static str)> {
    if FOREIGN.iter().any(|start| name.starts_with(start)) {
        let message =
            "only matters for backends that speak neither HTTP nor FastCGI, which are left out";
        return Some((NotNeeded, message));
    }
    let contains = |names: &str| names.split_whitespace().any(|known| known == name);
    let group = GROUPS.iter().find(|(_, _, names)| contains(names));
    group.map(|(level, message, _)| (*level, *message))
}
