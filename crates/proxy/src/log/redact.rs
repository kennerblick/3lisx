//! Keeps secrets of visitors out of the log. Names decide, so this is no guarantee.

use percent_encoding::percent_decode_str;

const HIDDEN: &str = "***";

/// Secret if the name of a parameter contains one of these.
const PARTS: [&str; 16] = [
    "token",
    "bearer",
    "refresh",
    "csrf",
    "xsrf",
    "nonce",
    "private_key",
    "privatekey",
    "secret",
    "passw",
    "signature",
    "apikey",
    "api_key",
    "credential",
    "sessi",
    "samlresponse",
];
const NAMES: [&str; 12] = [
    "assertion",
    "auth",
    "code",
    "jwt",
    "key",
    "otp",
    "pass",
    "pwd",
    "sid",
    "sig",
    "state",
    "ticket",
];

/// Replaces the values of parameters that usually contain secrets.
pub fn redact(query: &str) -> String {
    let mut result = String::with_capacity(query.len());
    for parameter in query.split_inclusive(['&', ';']) {
        let end = parameter.trim_end_matches(['&', ';']).len();
        let (parameter, separator) = parameter.split_at(end);
        match parameter.split_once('=') {
            Some((name, value)) if is_secret(name) || contains_secret(value) => {
                result.extend([name, "=", HIDDEN]);
            }
            _ => result.push_str(parameter),
        }
        result.push_str(separator);
    }
    result
}

/// The same for the query of an address.
pub fn redact_address(address: &str) -> String {
    match address.split_once('?') {
        Some((address, query)) => format!("{address}?{}", redact(query)),
        None => address.into(),
    }
}

/// Backends decode names, so `%74oken` is `token` for them.
fn is_secret(name: &str) -> bool {
    let name = decoded(name).to_ascii_lowercase().replace(['-', '.'], "_");
    NAMES.contains(&name.as_str()) || PARTS.iter().any(|part| name.contains(part))
}

/// Whether the value is itself an address with such a parameter, as for login pages.
fn contains_secret(value: &str) -> bool {
    let value = decoded(value).replace('?', "&");
    let mut parameters = value.split('&').filter_map(|p| p.split_once('='));
    parameters.any(|(name, _)| is_secret(name))
}

fn decoded(text: &str) -> String {
    percent_decode_str(text).decode_utf8_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_disappear_and_attacks_stay_visible() {
        for (query, expected) in [
            ("id=1%20union%20select%201,2", "id=1%20union%20select%201,2"),
            ("cmd=ls;a&&b=", "cmd=ls;a&&b="),
            ("a=1&access_token=x&b=2", "a=1&access_token=***&b=2"),
            (
                "X-Amz-Signature=x=y;PHPSESSID=z",
                "X-Amz-Signature=***;PHPSESSID=***",
            ),
            (
                "code=x&zipcode=1&Password=",
                "code=***&zipcode=1&Password=***",
            ),
            ("rd=https%3A%2F%2Fa%2F%3Fb%3D1%26token%3Dx", "rd=***"),
            ("rd=https://a/?token=x", "rd=***"),
            (
                "%74oken=x&access%5Ftoken=y",
                "%74oken=***&access%5Ftoken=***",
            ),
            ("Pass%77ord=x&a=b+c", "Pass%77ord=***&a=b+c"),
            ("rd=%2F%3Fa%3D1%26to%6Ben%3Dx", "rd=***"),
            (
                "private_key=a&privateKey=b&sig=c&_csrf=d&nonce=e&state=f",
                "private_key=***&privateKey=***&sig=***&_csrf=***&nonce=***&state=***",
            ),
            (
                "bearer=a&refresh=b&statement=1",
                "bearer=***&refresh=***&statement=1",
            ),
            (
                "rd=https%3A%2F%2Fa%2F%3Fb%3D1",
                "rd=https%3A%2F%2Fa%2F%3Fb%3D1",
            ),
        ] {
            assert_eq!(redact(query), expected);
        }
        assert_eq!(redact_address("https://a/b?sid=1"), "https://a/b?sid=***");
    }
}
