//! Codes of an authenticator app in addition to the password.

use std::time::{SystemTime, UNIX_EPOCH};

use aws_lc_rs::hmac::{HMAC_SHA1_FOR_LEGACY_USE_ONLY, Key, sign};
use serde_json::{Value, json};

use crate::{
    admin::{Answer, Management},
    login::cookie,
};

const FACTOR: &str = "/session/second-factor";
/// `SECRET` in Base32.
const ENCODED: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
const SECRET: &[u8] = b"12345678901234567890";

/// What an app shows, `ahead` periods from now.
fn code(ahead: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let period = now.as_secs() / 30 + ahead;
    let key = Key::new(HMAC_SHA1_FOR_LEGACY_USE_ONLY, SECRET);
    let tag = sign(&key, &period.to_be_bytes());
    let start = usize::from(tag.as_ref()[19] & 15);
    let part = tag.as_ref()[start..start + 4].try_into().unwrap();
    format!("{:06}", (u32::from_be_bytes(part) << 1 >> 1) % 1_000_000)
}

fn reason(answer: &Answer) -> String {
    let body: Value = serde_json::from_str(&answer.body).unwrap();
    body["reason"].as_str().unwrap_or_default().into()
}

#[test]
fn login_needs_a_code() {
    let management = Management::start("second-factor");
    let password = &management.password(&["create", "kim", "operator"]);
    let origin = &management.origin();
    let log_in = |password: &str, code: &str| {
        let content = json!({ "name": "kim", "password": password, "code": code });
        management.ask("POST", "/session", &[origin], &content.to_string())
    };
    let ask = |method: &str, path: &str, access: &str, content: &Value| {
        let headers = [access, origin];
        management.ask(method, path, &headers, &content.to_string())
    };
    let state = |access: &str| management.ask("GET", FACTOR, &[access], "").body;
    let remove = |access: &str, password: &str, code: &str| {
        let content = json!({ "password": password, "code": code });
        ask("POST", "/session/second-factor/remove", access, &content)
    };

    let session = &management.session("kim", password);
    let other = &management.session("kim", password);
    assert!(state(session).contains("false"));
    let proposal = ask("POST", FACTOR, session, &json!({}));
    let proposal: Value = serde_json::from_str(&proposal.body).unwrap();
    let uri = proposal["uri"].as_str().unwrap();
    assert!(uri.starts_with("otpauth://totp/3lisx:kim?secret="));
    assert!(uri.contains(proposal["secret"].as_str().unwrap()));

    let add = |access: &str, password: &str, secret: &str, code: &str| {
        let content = json!({ "password": password, "secret": secret, "code": code });
        ask("PUT", FACTOR, access, &content)
    };
    let first = &code(0);
    let token = &management.access("operator");
    assert_eq!(add(token, password, ENCODED, first).status, 400);
    assert_eq!(add(session, password, "short", first).status, 400);
    let wrong = add(session, password, ENCODED, "x");
    assert_eq!((wrong.status, reason(&wrong)), (403, "wrong-code".into()));
    assert_eq!(add(session, "wrong", ENCODED, first).status, 403);
    assert!(state(session).contains("false"));

    let added = add(session, password, ENCODED, first);
    assert_eq!(added.status, 200);
    let added: Value = serde_json::from_str(&added.body).unwrap();
    let recovery = |number: usize| added["recovery_codes"][number].as_str().unwrap();
    assert_eq!(add(session, password, ENCODED, &code(0)).status, 409);
    assert_eq!(management.status_with(session), 200);
    assert_eq!(management.status_with(other), 401, "started without a code");

    let missing = log_in(password, "");
    assert_eq!(
        (missing.status, reason(&missing)),
        (401, "code-missing".into())
    );
    let wrong = log_in("wrong", "");
    assert_eq!((wrong.status, reason(&wrong)), (401, String::new()));
    let used = log_in(password, first);
    assert_eq!((used.status, reason(&used)), (401, "wrong-code".into()));
    let second = &code(1);
    assert_eq!(log_in(password, second).status, 200);
    assert_eq!(log_in(password, second).status, 401, "works only once");
    assert_eq!(log_in(password, recovery(0)).status, 200);
    assert_eq!(log_in(password, recovery(0)).status, 401);
    assert!(state(session).contains('9'));

    let change = |code: &str| {
        let content = json!({ "current": password, "new": "another password", "code": code });
        ask("PUT", "/session/password", session, &content)
    };
    let missing = change("");
    assert_eq!(
        (missing.status, reason(&missing)),
        (403, "code-missing".into())
    );
    assert_eq!(reason(&change("x")), "wrong-code");

    let elsewhere = log_in(password, recovery(3));
    assert_eq!(elsewhere.status, 200);
    assert_eq!(remove(session, "wrong", recovery(1)).status, 403);
    assert_eq!(reason(&remove(session, password, "")), "code-missing");
    assert_eq!(remove(session, password, recovery(1)).status, 204);
    assert_eq!(
        management.status_with(&cookie(&elsewhere)),
        401,
        "other session"
    );
    assert_eq!(management.status_with(session), 200);
    assert_eq!(log_in(password, "").status, 200);

    assert_eq!(add(session, password, ENCODED, &code(0)).status, 200);
    let password = &management.password(&["reset-password", "kim"]);
    assert_eq!(log_in(password, "").status, 401, "still needs a code");
    let command = || management.command("user", &["remove-second-factor", "kim"]);
    assert!(command().status.success());
    assert_eq!(command().status.code(), Some(1));
    assert_eq!(log_in(password, "").status, 200);

    let access = &management.access("administrator");
    let audit = management.ask("GET", "/audit", &[access], "").body;
    for entry in [FACTOR, "added", "removed", "remove second factor kim"] {
        assert!(audit.contains(entry), "{entry}: {audit}");
    }
    assert!(!audit.contains(ENCODED) && !audit.contains(recovery(2)));
}
