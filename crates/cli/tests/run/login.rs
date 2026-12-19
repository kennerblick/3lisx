//! Users with passwords and their sessions.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    process::Output,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::admin::{Answer, Management};

impl Management {
    fn user(&self, args: &[&str]) -> Output {
        self.command("user", args)
    }

    pub fn password(&self, args: &[&str]) -> String {
        let output = self.user(args);
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap().trim().into()
    }

    /// What browsers add to requests of the own pages.
    pub fn origin(&self) -> String {
        format!("Origin: https://127.0.0.1:{}", self.port)
    }

    fn log_in(&self, name: &str, password: &str) -> Answer {
        let content = json!({ "name": name, "password": password }).to_string();
        self.ask("POST", "/session", &[&self.origin()], &content)
    }

    /// The header with the cookie of a new session.
    pub fn session(&self, name: &str, password: &str) -> String {
        let answer = self.log_in(name, password);
        assert_eq!(answer.status, 200);
        cookie(&answer)
    }

    pub fn status_with(&self, access: &str) -> u16 {
        self.ask("GET", "/status", &[access], "").status
    }
}

/// The header with the cookie that an answer sets.
pub fn cookie(answer: &Answer) -> String {
    let cookie = set_cookie(answer);
    format!("Cookie: other=1; {}", cookie.split(';').next().unwrap())
}

/// `Answer` has the headers in lower case, so the name of the cookie is corrected.
fn set_cookie(answer: &Answer) -> String {
    let mut lines = answer.headers.lines();
    let cookie = lines.find_map(|line| line.strip_prefix("set-cookie: "));
    cookie.unwrap().replace("__host-", "__Host-")
}

#[test]
fn session_gives_access_until_it_ends() {
    let management = Management::start("login-session");
    let password = management.password(&["create", "kim", "administrator"]);
    let answer = management.log_in("kim", &password);
    let account: Value = serde_json::from_str(&answer.body).unwrap();
    assert_eq!(account, json!({ "name": "kim", "role": "administrator" }));
    let cookie = set_cookie(&answer);
    assert!(cookie.ends_with("; path=/; secure; httponly; samesite=strict"));

    let session = &management.session("kim", &password);
    let origin = &management.origin();
    let (base, text) = management.active(session);
    let put = |origin: &[&str]| {
        let headers = [&[session.as_str(), base.as_str()], origin].concat();
        management.ask("PUT", "/config", &headers, &text).status
    };
    assert_eq!(put(&[]), 403);
    assert_eq!(put(&["Origin: https://example.com"]), 403);
    assert_eq!(put(&["Origin: null"]), 403);
    assert_eq!(put(&[&origin.replace("https", "http")]), 403);
    assert_eq!(put(&[origin]), 200);

    let log_out = |headers: &[&str]| management.ask("DELETE", "/session", headers, "");
    assert_eq!(log_out(&[session]).status, 403);
    let answer = log_out(&[session, origin]);
    assert_eq!(answer.status, 204);
    assert!(set_cookie(&answer).ends_with("max-age=0"));
    assert_eq!(management.status_with(session), 401);

    let session = &management.session("kim", &password);
    assert_eq!(management.status_with(session), 200);
    assert!(management.user(&["delete", "kim"]).status.success());
    assert_eq!(management.status_with(session), 401);
    assert_eq!(management.log_in("kim", &password).status, 401);

    let access = &management.access("administrator");
    let audit = management.ask("GET", "/audit", &[access], "").body;
    for entry in [
        "create user kim",
        "logged in from 127.0.0.1",
        "logged out",
        "PUT /config",
        "GET /config",
    ] {
        assert!(audit.contains(entry), "{entry}: {audit}");
    }
    assert!(!audit.contains(&password));
}

#[test]
fn passwords_are_changed() {
    let management = Management::start("login-password");
    let first = management.password(&["create", "kim", "read-only"]);
    let (one, two) = (
        management.session("kim", &first),
        management.session("kim", &first),
    );
    let origin = &management.origin();
    let change = |access: &str, current: &str, new: &str| {
        let content = json!({ "current": current, "new": new }).to_string();
        let headers = [access, origin];
        management.ask("PUT", "/session/password", &headers, &content)
    };
    let second = &format!("{first} für Müller");
    assert_eq!(change(&one, &first, "too short").status, 400);
    assert_eq!(change(&one, &first, &"a".repeat(1001)).status, 400);
    assert_eq!(change(&one, &first[1..], second).status, 403);
    let token = &management.access("operator");
    assert_eq!(change(token, &first, second).status, 400);
    assert_eq!(change(&one, &first, second).status, 204);
    assert_eq!(management.status_with(&one), 401);
    assert_eq!(management.status_with(&two), 401);
    assert_eq!(management.log_in("kim", &first).status, 401);

    let session = &management.session("kim", second);
    let third = management.password(&["reset-password", "kim"]);
    assert_eq!(management.status_with(session), 401);
    assert_eq!(management.log_in("kim", &third).status, 200);

    // Scripts read the list, so a warning must not be a part of it.
    let readable = fs::Permissions::from_mode(0o644);
    fs::set_permissions(management.state.join("management.db"), readable).unwrap();
    let list = management.user(&["list"]);
    let warning = String::from_utf8(list.stderr).unwrap();
    assert!(warning.contains("other users had access"), "{warning}");
    assert_eq!(String::from_utf8(list.stdout).unwrap(), "kim  read-only\n");
    for wrong in [
        ["create", "kim", "operator"].as_slice(),
        &["create", "lou", "king"],
        &["reset-password", "lou"],
        &["delete", "lou"],
    ] {
        assert_eq!(management.user(wrong).status.code(), Some(1), "{wrong:?}");
    }
}

#[test]
fn guessing_is_stopped() {
    let management = Management::start("login-guessing");
    let password = management.password(&["create", "kim", "operator"]);
    let credentials = json!({ "name": "kim", "password": password }).to_string();
    for origin in [&[][..], &["Origin: https://example.com"]] {
        let answer = management.ask("POST", "/session", origin, &credentials);
        assert_eq!(answer.status, 403);
        assert!(!answer.headers.contains("set-cookie"));
    }
    let nonsense = management.ask("POST", "/session", &[&management.origin()], &password);
    assert_eq!(nonsense.status, 400);
    assert!(!nonsense.body.contains(&password));

    let wrong = &password[1..];
    for _ in 0..2 {
        assert_eq!(management.log_in("kim", wrong).status, 401);
    }
    let session = &management.session("kim", &password);
    let unknown = management.log_in("lou", &password);
    let long = management.log_in("kim", &password.repeat(100));
    assert_eq!((unknown.status, unknown.body), (401, long.body));
    for _ in 0..3 {
        assert_eq!(management.log_in("kim", wrong).status, 401);
    }
    assert_eq!(management.status_with(session), 200, "still logged in");
    // Other users of this machine have the same address, so they must not lock anybody out.
    let start = Instant::now();
    assert_eq!(management.log_in("kim", &password).status, 200);
    assert!(start.elapsed() >= Duration::from_secs(1));
    let start = Instant::now();
    assert_eq!(management.log_in("kim", &password).status, 200);
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn own_sessions_are_listed_and_ended() {
    let management = Management::start("login-sessions");
    let password = management.password(&["create", "kim", "read-only"]);
    let other = management.password(&["create", "lou", "read-only"]);
    let origin = &management.origin();
    let first = &management.session("kim", &password);
    let second = &management.session("kim", &password);
    let foreign = &management.session("lou", &other);

    let list = |access: &str| -> Vec<Value> {
        let answer = management.ask("GET", "/sessions", &[access], "");
        assert_eq!(answer.status, 200);
        serde_json::from_str(&answer.body).unwrap()
    };
    let sessions = list(first);
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0]["client"], "127.0.0.1");
    assert_eq!(
        (&sessions[0]["current"], &sessions[1]["current"]),
        (&json!(false), &json!(true))
    );
    let path = format!("/sessions/{}", sessions[0]["id"].as_str().unwrap());
    let end = |access: &str| {
        management
            .ask("DELETE", &path, &[access, origin], "")
            .status
    };
    assert_eq!(end(foreign), 404);
    assert_eq!(
        management.ask("DELETE", &path, &[first], "").status,
        403,
        "no Origin"
    );
    assert_eq!(end(first), 204);
    assert_eq!(end(first), 404);
    assert_eq!(management.status_with(second), 401);
    assert_eq!(management.status_with(first), 200);

    let content = json!({ "name": "kim", "password": password }).to_string();
    let answer = management.ask("POST", "/session", &[first, origin], &content);
    assert_eq!(answer.status, 200);
    assert_eq!(
        management.status_with(first),
        401,
        "replaced by the new one"
    );
}
