//! What accounts without the role of an administrator try in order to get more (ADR-0041).

use std::{fs, os::unix::fs::symlink, path::Path};

use serde_json::{Value, json};

use crate::{
    admin::{Answer, Management},
    common::free_port,
    request,
};

const WEAK_ROLES: [&str; 2] = ["read-only", "operator"];

const REDIRECT: &str = "redirect = \"https://example.com{uri}\"";

/// A site that delivers this directory.
fn publishing(root: &Path) -> Value {
    json!({
        "hosts": ["attacker.example"],
        "listeners": ["front"],
        "certificate": "localhost",
        "route": [{ "path": "/", "root": root }],
    })
}

fn body(answer: &Answer) -> Value {
    serde_json::from_str(&answer.body).unwrap()
}

impl Management {
    fn check(&self, access: &str, text: &str) -> Answer {
        self.ask("POST", "/config/check", &[access], text)
    }

    fn edit(&self, access: &str, change: &Value) -> Answer {
        self.ask("POST", "/config/edit", &[access], &change.to_string())
    }
}

#[test]
fn only_administrators_activate() {
    let management = Management::start("roles-activate");
    let administrator = &management.access("administrator");
    let (base, original) = management.active(administrator);
    let before = management.ask("GET", "/status", &[administrator], "").body;
    let version = base.split('"').nth(1).unwrap();

    let directory = management.directory();
    let keys = directory.join("certs");
    fs::create_dir(&keys).unwrap();
    fs::write(keys.join("key.pem"), "secret").unwrap();
    let link = directory.join("harmless");
    symlink(&keys, &link).unwrap();
    let dotted = directory.join("certs/../certs");

    let part = |text: String| format!("{original}\n{text}");
    let listener = format!(
        "[[listener]]\nname = \"new\"\naddress = \"0.0.0.0:{}\"\nprotocol = \"http\"\n",
        free_port()
    );
    let mut attacks = vec![
        part(listener),
        original.replace("https://localhost:", "http://169.254.169.254:"),
        original.replace(
            "[admin]\naddress = \"127.0.0.1",
            "[admin]\naddress = \"0.0.0.0",
        ),
        original.replace("https://example.com", "https://attacker.example"),
        // Even without any difference.
        original.clone(),
    ];
    for root in [&keys, &link, &dotted] {
        let attack = original.replace(REDIRECT, &format!("root = {root:?}"));
        let checked = body(&management.check(administrator, &attack));
        assert_eq!(checked["valid"], true, "would work: {checked}");
        attacks.push(attack);
    }

    let mut accounts: Vec<Vec<String>> = Vec::new();
    for role in WEAK_ROLES {
        accounts.push(vec![management.access(role)]);
        let name = format!("user-{role}");
        let password = management.password(&["create", &name, role]);
        let session = management.session(&name, &password);
        accounts.push(vec![session, management.origin()]);
    }
    for account in &accounts {
        let mut headers: Vec<&str> = account.iter().map(String::as_str).collect();
        headers.push(&base);
        let tries = |method: &str, path: &str, text: &str| {
            let answer = management.ask(method, path, &headers, text);
            assert_eq!(answer.status, 403, "{method} {path} {text}");
            assert!(answer.body.contains("administrator"), "{}", answer.body);
        };
        for attack in &attacks {
            tries("PUT", "/config", attack);
        }
        for root in [&keys, &link, &dotted] {
            let site = publishing(root).to_string();
            tries("PUT", "/sites/attacker", &site);
        }
        tries("DELETE", "/sites/attacker", "");
        let again = format!("/config/versions/{version}/activate");
        tries("POST", &again, "");
    }
    assert_eq!(management.active(administrator).1, original);
    let file = fs::read_to_string(directory.join("config.toml")).unwrap();
    assert_eq!(file, original);
    let after = management.ask("GET", "/status", &[administrator], "").body;
    assert_eq!(after, before);
    let response = request(&management.server, management.front);
    assert_eq!(response, "307 https://example.com/secret?token=geheim");
}

#[test]
fn checks_do_not_tell_which_files_exist() {
    let management = Management::start("roles-oracle");
    let directory = management.directory();
    let files = directory.join("files");
    fs::create_dir(&files).unwrap();
    fs::write(files.join("here"), "secret").unwrap();
    fs::create_dir(files.join("here.d")).unwrap();
    let administrator = &management.access("administrator");
    let (_, text) = management.active(administrator);
    let path = |name: &str| files.join(name).display().to_string();

    let texts = |found: &str| {
        let [file, log, folder] = ["", ".d/a.log", ".d"].map(|end| path(&format!("{found}{end}")));
        [
            text.replace(REDIRECT, &format!("root = {folder:?}")),
            format!("{text}\n[[log]]\nfile = {log:?}\n"),
            format!("{text}\n[[certificate]]\nname = \"new\"\nchain = {file:?}\nkey = {file:?}\n"),
            // A mistake of another kind must not change that.
            format!("{text}\n[[log]]\nfile = {log:?}\nhosts = [\"unknown.example\"]\n"),
        ]
    };
    let edits = |found: &str| {
        let [file, folder] = ["", ".d"].map(|end| path(&format!("{found}{end}")));
        let mut script = publishing(Path::new(&folder));
        script["route"][0] = json!({ "path": "/", "upstream": "php", "script_root": folder });
        [
            json!({ "site": { "new": publishing(Path::new(&folder)) } }),
            json!({ "certificate": { "new": { "chain": file, "key": file } } }),
            json!({
                "upstream": { "php": { "servers": ["fastcgi://localhost:1"] } },
                "site": { "new": script },
            }),
        ]
    };
    // "gone!" has another length, so that nothing depends on it.
    let found = |access: &str, name: &str| -> Vec<String> {
        let checked = texts(name).map(|text| management.check(access, &text));
        let edited = edits(name).map(|change| management.edit(access, &change));
        let answers = checked.into_iter().chain(edited);
        let mut contents = answers.map(|answer| {
            assert_eq!(answer.status, 200, "{}", answer.body);
            answer.body.replace(&path(name), "PATH")
        });
        contents.by_ref().collect()
    };
    for role in WEAK_ROLES {
        let access = &management.access(role);
        let (here, gone) = (found(access, "here"), found(access, "gone!"));
        assert_eq!(here, gone, "{role}");
        for answer in &here {
            let answer: Value = serde_json::from_str(answer).unwrap();
            assert_eq!(answer["files_checked"], false);
        }
    }
    let (here, gone) = (found(administrator, "here"), found(administrator, "gone!"));
    for (here, gone) in here.iter().zip(&gone) {
        assert_ne!(here, gone, "administrators see the difference");
        assert!(here.contains("\"files_checked\":true"), "{here}");
    }
}

#[test]
fn checks_are_limited_and_logged() {
    let management = Management::start("roles-limits");
    let reader = &management.access("read-only");
    let administrator = &management.access("administrator");
    let (_, text) = management.active(reader);

    let routes = |number: usize| {
        let route =
            |i| format!("[[site.route]]\npath = \"/{i}\"\nredirect = \"https://a.example\"\n");
        let routes: String = (0..number).map(route).collect();
        format!("{text}\n{routes}")
    };
    let long = format!("{text}\n#{}", "a".repeat(256 * 1024));
    let changes = |number: usize| {
        let part = |i| {
            (
                format!("u{i}"),
                json!({ "servers": ["http://localhost:1"] }),
            )
        };
        let parts: serde_json::Map<String, Value> = (0..number).map(part).collect();
        json!({ "upstream": parts })
    };
    for (what, answer) in [
        ("long", management.check(reader, &long)),
        ("many", management.check(reader, &routes(1001))),
    ] {
        assert_eq!(answer.status, 413, "{what}");
        assert!(answer.body.contains("only administrators"), "{what}");
    }
    assert_eq!(management.check(administrator, &long).status, 200);
    assert_eq!(management.check(administrator, &routes(1001)).status, 200);
    for access in [reader, administrator] {
        assert_eq!(management.edit(access, &changes(101)).status, 400);
        assert_eq!(management.edit(access, &changes(100)).status, 200);
    }

    let checks = || management.check(reader, &text);
    let refused = (0..31)
        .map(|_| checks())
        .find(|answer| answer.status != 200);
    let refused = refused.unwrap();
    assert_eq!(refused.status, 429);
    assert!(refused.headers.contains("retry-after: 60"));
    assert_eq!(management.check(administrator, &text).status, 200);
    assert_eq!(management.active(reader).1, text, "reading goes on");

    let log = management.ask("GET", "/audit", &[administrator], "");
    let log = body(&log);
    let of_reader = |entry: &&Value| entry["who"] == "read-only";
    let entries: Vec<&Value> = log.as_array().unwrap().iter().filter(of_reader).collect();
    assert_eq!(entries[0]["action"], "POST /config/check");
    assert_eq!(entries[0]["detail"], "valid");
    assert!(entries.len() <= 30, "{}", entries.len());
}

#[test]
fn consequences_of_a_role_are_named() {
    let management = Management::start("roles-notes");
    for (role, note) in [
        ("read-only", ""),
        ("operator", "cannot activate"),
        ("administrator", "private keys"),
    ] {
        for (command, args) in [
            (
                "token",
                ["create", &format!("token-{role}"), role, "1"].as_slice(),
            ),
            ("user", &["create", &format!("user-{role}"), role]),
        ] {
            let output = management.command(command, args);
            let shown = String::from_utf8(output.stderr).unwrap();
            assert!(shown.contains(note), "{role}: {shown}");
            assert_eq!(shown.contains("note: "), !note.is_empty(), "{shown}");
            let secret = String::from_utf8(output.stdout).unwrap();
            assert_eq!(secret.lines().count(), 1, "only the secret");
        }
    }
}
