use std::cmp::Reverse;

use super::matcher::{single_path, split};
use crate::directive::Directive;

/// In which order Caddy uses the directives of a block, wherever they are in it.
const ORDER: &str = "tracing map vars fs root log_append log_skip log_name log_level header \
                     copy_response_headers request_body timeouts redir method rewrite uri \
                     try_files basic_auth forward_auth request_header encode push intercept \
                     templates invoke handle route abort error copy_response respond metrics \
                     reverse_proxy php_fastcgi file_server acme_server";

/// Unknown ones come first, so that nothing is used that they could prevent.
fn position(line: &Directive) -> usize {
    let name = match line.name.as_str() {
        "basicauth" => "basic_auth",
        "handle_path" => "handle",
        name => name,
    };
    let position = ORDER.split_whitespace().position(|known| known == name);
    position.map_or(0, |position| position + 1)
}

/// Among the same directives, those with the longest path come first and those without a
/// matcher last. Other matchers keep their place.
pub fn sort<'a>(lines: &mut [&'a Directive], definitions: &[&'a Directive]) {
    let matcher = |line: &&'a Directive| split(&line.arguments).0.filter(|matcher| *matcher != "*");
    lines.sort_by_key(|line| (position(line), matcher(line).is_none()));
    let path = |line: &&'a Directive| single_path(matcher(line), definitions);
    let belong_together = |one: &&'a Directive, other: &&'a Directive| {
        position(one) == position(other) && path(one).is_some() && path(other).is_some()
    };
    for group in lines.chunk_by_mut(belong_together) {
        group.sort_by_key(|line| {
            let path = path(line).unwrap_or_default();
            let start = path.trim_end_matches('*');
            (Reverse(start.len()), start != path, path)
        });
    }
}
