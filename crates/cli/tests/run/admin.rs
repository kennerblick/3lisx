//! The management process next to a running server.

use std::{
    fs,
    io::{BufRead, BufReader, Lines},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Output, Stdio},
};

use serde_json::Value;

use crate::{
    common::{Running, free_port, parse},
    config,
    openapi::assert_described,
    request,
};

pub struct Management {
    pub server: Running,
    pub front: u16,
    pub port: u16,
    pub state: PathBuf,
    process: Child,
    /// The log of the process.
    pub log: Lines<BufReader<ChildStdout>>,
}

pub struct Answer {
    pub status: u16,
    pub headers: String,
    pub body: String,
}

impl Management {
    pub fn start(name: &str) -> Self {
        Self::start_at(name, "127.0.0.1")
    }

    fn start_at(name: &str, address: &str) -> Self {
        let (front, back, port) = (free_port(), free_port(), free_port());
        let server = Running::start(name, |directory| {
            let config = config(directory, front, back);
            format!("{config}\n[admin]\naddress = \"{address}:{port}\"\n")
        });
        let state = server.directory.join("admin");
        let mut process = Command::new(env!("CARGO_BIN_EXE_3lisx"))
            .arg("admin")
            .arg(server.directory.join("config.toml"))
            .env("STATE_DIRECTORY", &state)
            .env("RUNTIME_DIRECTORY", &server.directory)
            .env("SSL_CERT_FILE", server.directory.join("localhost"))
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut log = BufReader::new(process.stdout.take().unwrap()).lines();
        assert!(log.any(|line| parse(&line.unwrap())["event"] == "listening"));
        Self {
            server,
            front,
            port,
            state,
            process,
            log,
        }
    }

    fn token(&self, args: &[&str]) -> Output {
        self.command("token", args)
    }

    pub fn command(&self, name: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_3lisx"))
            .arg(name)
            .args(args)
            .env("STATE_DIRECTORY", &self.state)
            .output()
            .unwrap()
    }

    /// The header with a new token.
    pub fn access(&self, role: &str) -> String {
        let output = self.token(&["create", role, role, "1"]);
        let token = String::from_utf8(output.stdout).unwrap();
        format!("Authorization: Bearer {}", token.trim())
    }

    /// `text` is the body, unless it is empty.
    pub fn ask(&self, method: &str, path: &str, headers: &[&str], text: &str) -> Answer {
        let body = self.server.directory.join("body");
        fs::write(&body, text).unwrap();
        let mut curl = Command::new("curl");
        curl.args(["--silent", "--include", "--request", method]);
        curl.arg("--cacert").arg(self.state.join("certificate.pem"));
        curl.args(headers.iter().flat_map(|header| ["--header", header]));
        if !text.is_empty() {
            curl.arg("--data-binary")
                .arg(format!("@{}", body.display()));
            curl.args(["--header", "Expect:"]);
        }
        curl.arg(format!("https://127.0.0.1:{}/api/v1{path}", self.port));
        let output = String::from_utf8(curl.output().unwrap().stdout).unwrap();
        let (headers, body) = output.split_once("\r\n\r\n").unwrap();
        let status = headers.split(' ').nth(1).unwrap().parse().unwrap();
        assert_described(method, path, status, body);
        Answer {
            status,
            headers: headers.to_lowercase(),
            body: body.into(),
        }
    }

    pub fn directory(&self) -> &Path {
        &self.server.directory
    }

    fn file(&self) -> PathBuf {
        self.server.directory.join("config.toml")
    }

    pub fn active(&self, access: &str) -> (String, String) {
        let answer = self.ask("GET", "/config", &[access], "");
        assert_eq!(answer.status, 200);
        let tag = answer.headers.lines().find(|line| line.starts_with("etag"));
        let tag = tag.unwrap().replace("etag", "If-Match");
        (tag, answer.body)
    }
}

impl Drop for Management {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[test]
fn configuration_is_activated_and_written() {
    let management = Management::start("admin-config");
    let access = &management.access("administrator");
    let (base, original) = management.active(access);
    let changed = original.replace("example.com", "example.org");
    let put = |text: &str| management.ask("PUT", "/config", &[access, &base], text);

    let answer = management.ask("POST", "/config/check", &[access], "nonsense");
    let result: Value = serde_json::from_str(&answer.body).unwrap();
    assert_eq!(
        (answer.status, &result["valid"]),
        (200, &Value::Bool(false))
    );

    let refused = put("nonsense");
    assert_eq!(refused.status, 422);
    assert!(refused.headers.contains("application/problem+json"));
    let problem: Value = serde_json::from_str(&refused.body).unwrap();
    assert_eq!(problem["problems"][0]["severity"], "error");
    let unconditional = management.ask("PUT", "/config", &[access], &changed);
    assert_eq!(unconditional.status, 428);
    assert_eq!(fs::read_to_string(management.file()).unwrap(), original);

    assert_eq!(put(&changed).status, 200);
    assert_eq!(fs::read_to_string(management.file()).unwrap(), changed);
    let mode = fs::metadata(management.file())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o644);
    let response = request(&management.server, management.front);
    assert_eq!(response, "307 https://example.org/secret?token=geheim");

    assert_eq!(put(&original).status, 412);
    assert_eq!(fs::read_to_string(management.file()).unwrap(), changed);
    assert!(!management.server.directory.join("config.toml.new").exists());
}

#[test]
fn older_version_is_activated_with_the_api() {
    let management = Management::start("admin-history");
    let access = &management.access("administrator");
    let (base, original) = management.active(access);
    let first = base.split('"').nth(1).unwrap().to_owned();
    let changed = original.replace("example.com", "example.org");
    let path = "/config?comment=Umzug%20f%C3%BCr%20M%C3%BCller";
    let answer = management.ask("PUT", path, &[access, &base], &changed);
    assert_eq!(answer.status, 200);

    let kept = management.ask("GET", &format!("/config/versions/{first}"), &[access], "");
    assert_eq!((kept.status, kept.body.as_str()), (200, original.as_str()));
    let back = format!("/config/versions/{}/activate", &first[..12]);
    let activate = |base: &str| management.ask("POST", &back, &[access, base], "");
    assert_eq!(activate(&base).status, 412);
    let (base, _) = management.active(access);
    assert_eq!(activate(&base).status, 200);
    assert_eq!(fs::read_to_string(management.file()).unwrap(), original);

    let versions = management.ask("GET", "/config/versions", &[access], "");
    let versions: Value = serde_json::from_str(&versions.body).unwrap();
    assert_eq!(versions.as_array().unwrap().len(), 3);
    assert_eq!(versions[0]["user"], "");
    assert_eq!(versions[1]["user"], "administrator");
    assert_eq!(versions[1]["comment"], "Umzug für Müller");
    assert_eq!(versions[2]["version"], first.as_str());

    for unknown in ["0000", "..%2Fconfig", "xyz", "%FF"] {
        let path = format!("/config/versions/{unknown}");
        assert_eq!(management.ask("GET", &path, &[access], "").status, 404);
    }
}

#[test]
fn audit_log_shows_changes_and_refusals() {
    let management = Management::start("admin-audit");
    let operator = &management.access("operator");
    let reader = &management.access("read-only");
    let administrator = &management.access("administrator");
    let (base, text) = management.active(operator);
    let put = |access: &str, path: &str, text: &str| {
        let answer = management.ask("PUT", path, &[access, &base], text);
        answer.status
    };
    assert_eq!(put(administrator, "/config?comment=a%0Ab", &text), 400);
    assert_eq!(
        put(
            administrator,
            &format!("/config?comment={}", "a".repeat(201)),
            &text
        ),
        400
    );
    assert_eq!(put(reader, "/config", &text), 403);
    assert_eq!(put(administrator, "/config", "nonsense"), 422);
    assert_eq!(put(administrator, "/config?comment=same", &text), 200);
    assert_eq!(management.ask("GET", "/audit", &[operator], "").status, 403);
    assert_eq!(management.ask("GET", "/audit", &[], "").status, 401);

    let audit = |path: &str| -> Vec<Value> {
        let answer = management.ask("GET", path, &[administrator], "");
        assert_eq!(answer.status, 200);
        serde_json::from_str(&answer.body).unwrap()
    };
    let entries = audit("/audit");
    let found: Vec<_> = entries
        .iter()
        .map(|e| (e["who"].as_str(), e["action"].as_str(), e["done"].as_bool()))
        .collect();
    let entry = |who, action, done| (Some(who), Some(action), Some(done));
    assert_eq!(
        found,
        [
            entry("operator", "GET /audit", false),
            entry("administrator", "PUT /config", true),
            entry("administrator", "PUT /config", false),
            entry("read-only", "PUT /config", false),
            entry("operator", "GET /config", true),
            entry("command line", "create token administrator", true),
            entry("command line", "create token read-only", true),
            entry("command line", "create token operator", true),
        ]
    );
    assert!(entries[1]["detail"].as_str().unwrap().ends_with(" same"));
    let older = audit(&format!("/audit?before={}", entries[6]["id"]));
    assert_eq!(older, entries[7..]);
}

#[test]
fn single_sites_are_changed() {
    let management = Management::start("admin-sites");
    let access = &management.access("administrator");
    let (base, text) = management.active(access);
    let text = format!(
        "{text}\n[[listener]]\nname = \"plain\"\naddress = \"127.0.0.1:{}\"\nprotocol = \"http\"\n",
        free_port()
    );
    let answer = management.ask("PUT", "/config", &[access, &base], &text);
    assert_eq!(answer.status, 200);
    let (base, _) = management.active(access);
    let put = |base: &str, path: &str, site: &Value| {
        management.ask("PUT", path, &[access, base], &site.to_string())
    };
    let json = |path: &str| -> Value {
        let answer = management.ask("GET", path, &[access], "");
        assert!(answer.headers.contains("etag: "));
        serde_json::from_str(&answer.body).unwrap()
    };
    let mut site = serde_json::json!({
        "hosts": ["new.example"],
        "listeners": ["plain"],
        "limit": { "requests_per_second": 20, "burst": 100 },
        "max_body_mib": 2000,
        "headers": { "Server": "", "X-Frame-Options": "DENY" },
        "route": [{ "path": "/", "upstream": "back" }],
    });

    let other_name = serde_json::json!({ "name": "other", "hosts": [], "listeners": [] });
    for wrong in [
        &other_name,
        &Value::Null,
        &serde_json::json!({ "host": "a" }),
    ] {
        assert_eq!(put(&base, "/sites/new", wrong).status, 400);
    }
    assert_eq!(put("X-Nothing: 1", "/sites/new", &site).status, 428);
    assert_eq!(put("If-Match: \"0\"", "/sites/new", &site).status, 412);
    assert_eq!(put(&base, "/sites/a%20b", &site).status, 422);
    assert_eq!(fs::read_to_string(management.file()).unwrap(), text);

    assert_eq!(put(&base, "/sites/new?comment=first", &site).status, 200);
    site["name"] = "new".into();
    assert_eq!(json("/sites/new"), site);
    assert_eq!(json("/sites").as_array().unwrap().len(), 3);

    let remove = |base: &str, path| management.ask("DELETE", path, &[access, base], "").status;
    let (base, with_site) = management.active(access);
    assert_eq!(fs::read_to_string(management.file()).unwrap(), with_site);
    assert_eq!(remove(&base, "/sites/old"), 404);
    assert_eq!(remove("If-Match: \"0\"", "/sites/new"), 412);
    assert_eq!(remove(&base, "/sites/new"), 200);
    assert_eq!(fs::read_to_string(management.file()).unwrap(), text);
    for path in ["/sites/new", "/sites/%FF"] {
        assert_eq!(management.ask("GET", path, &[access], "").status, 404);
    }
}

#[test]
fn weaknesses_of_a_site_are_found() {
    let management = Management::start("admin-scan");
    let administrator = &management.access("administrator");
    let access = &management.access("operator");
    let (base, text) = management.active(access);
    let listeners = "listeners = [\"back\"]";
    let redirect = "redirect = \"https://example.com{uri}\"";
    let forwards = "[[site.route]]\npath = \"/app\"\nupstream = \"back\"";
    let named = text
        .replace(listeners, &format!("name = \"shop\"\n{listeners}"))
        .replace(redirect, &format!("{redirect}\n{forwards}"));
    let answer = management.ask("PUT", "/config", &[administrator, &base], &named);
    assert_eq!(answer.status, 200, "{}", answer.body);

    let reader = &management.access("read-only");
    let scan = |access: &str, name: &str| {
        management.ask("POST", &format!("/sites/{name}/scan"), &[access], "")
    };
    assert_eq!(scan(reader, "shop").status, 403);
    assert_eq!(scan(access, "other").status, 404);
    let answer = scan(access, "shop");
    assert_eq!(answer.status, 200, "{}", answer.body);
    let report: Value = serde_json::from_str(&answer.body).unwrap();
    assert_eq!(report["checked"], serde_json::json!(["localhost"]));
    assert_eq!(report["skipped"], serde_json::json!([]));
    let findings = report["findings"].as_array().unwrap();
    let ids: Vec<_> = findings.iter().map(|one| &one["id"]).collect();
    assert_eq!(ids, ["no-request-limit", "no-hsts"], "{report}");

    let log = management.ask("GET", "/audit", &[administrator], "").body;
    assert!(log.contains("POST /sites/shop/scan"), "{log}");
    assert!(log.contains("localhost: 2 findings"), "{log}");
}

#[test]
fn several_parts_are_changed_at_once() {
    let management = Management::start("admin-parts");
    let access = &management.access("administrator");
    let (base, text) = management.active(access);
    let edit =
        |content: Value| management.ask("POST", "/config/edit", &[access], &content.to_string());
    let names = |path: &str| -> Vec<String> {
        let answer = management.ask("GET", path, &[access], "");
        let parts: Vec<Value> = serde_json::from_str(&answer.body).unwrap();
        let names = parts.iter().map(|part| part["name"].as_str().unwrap());
        names.map(Into::into).collect()
    };
    assert_eq!(names("/listeners"), ["front", "back"]);
    assert_eq!(names("/certificates"), ["localhost"]);
    let certificates = management.ask("GET", "/certificates", &[access], "").body;
    let certificates: Value = serde_json::from_str(&certificates).unwrap();
    let time = |name: &str| certificates[0][name].as_str().unwrap().to_owned();
    assert!(time("valid_from") < time("expires"));

    let answer = edit(serde_json::json!({
        "upstream": { "app": { "servers": ["http://localhost:1"] } },
        "site": { "app": {
            "hosts": ["app.localhost"],
            "listeners": ["front"],
            "certificate": "missing",
            "route": [{ "path": "/", "upstream": "app" }],
        } },
    }));
    assert_eq!(answer.status, 200);
    let edited: Value = serde_json::from_str(&answer.body).unwrap();
    assert_eq!(edited["valid"], false);
    assert_eq!(edited["problems"][0]["at"], "site[2].certificate");
    assert_eq!(management.active(access).1, text, "nothing is activated");

    let answer = edit(serde_json::json!({
        "upstream": { "app": { "servers": ["http://localhost:1"] } },
    }));
    assert!(
        answer
            .headers
            .contains(&base.to_lowercase().replace("if-match", "etag"))
    );
    let edited: Value = serde_json::from_str(&answer.body).unwrap();
    assert_eq!(edited["valid"], true);
    let new = edited["configuration"].as_str().unwrap();
    let answer = management.ask("PUT", "/config", &[access, &base], new);
    assert_eq!(answer.status, 200);
    assert_eq!(names("/upstreams"), ["back", "app"]);

    let removed = edit(serde_json::json!({ "upstream": { "app": null } }));
    let removed: Value = serde_json::from_str(&removed.body).unwrap();
    assert_eq!(removed["configuration"], text);
    assert_eq!(
        edit(serde_json::json!({ "site": { "a": null } })).status,
        404
    );
    for wrong in [
        serde_json::json!({ "listener": {} }),
        serde_json::json!({ "upstream": { "a": { "name": "b", "servers": [] } } }),
        serde_json::json!({ "upstream": { "a": 1 } }),
    ] {
        assert_eq!(edit(wrong).status, 400);
    }
}

#[test]
fn routes_that_lose_their_login_are_reported() {
    let management = Management::start("admin-login");
    let access = &management.access("administrator");
    let (base, text) = management.active(access);
    const ROUTE: &str = "redirect = \"https://example.com{uri}\"";
    assert!(text.contains(ROUTE));
    let (before, last_site) = text.rsplit_once("[[site]]").unwrap();
    let last_site = last_site.replace(ROUTE, &format!("login = \"auth\"\n{ROUTE}"));
    let protected = format!(
        "{before}[[site]]\nname = \"back\"{last_site}\n\
         [[login]]\nname = \"auth\"\nupstream = \"back\"\npath = \"/authz\"\n"
    );
    let answer = management.ask("PUT", "/config", &[access, &base], &protected);
    assert_eq!(answer.status, 200, "{}", answer.body);
    let logins = management.ask("GET", "/logins", &[access], "").body;
    let logins: Value = serde_json::from_str(&logins).unwrap();
    assert_eq!(logins[0]["name"], "auth");

    let warnings = |path: &str, body: &str| -> Vec<Value> {
        let answer = management.ask("POST", path, &[access], body).body;
        let mut answer: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(answer["valid"], true, "{answer}");
        let problems = answer["problems"].as_array_mut().unwrap();
        problems.retain(|problem| problem["message"].to_string().contains("login"));
        problems.clone()
    };
    let part = serde_json::json!({ "site": { "back": {
        "hosts": ["localhost"],
        "listeners": ["back"],
        "certificate": "localhost",
        "route": [{ "path": "/", "upstream": "back" }],
    } } });
    let open = protected.replace("login = \"auth\"\n", "");
    for found in [
        warnings("/config/edit", &part.to_string()),
        warnings("/config/check", &open),
    ] {
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0]["severity"], "warning");
        assert_eq!(found[0]["at"], "site[1].route[0]");
    }
    assert!(warnings("/config/check", &protected).is_empty());
}

#[test]
fn edits_that_are_not_active_are_not_overwritten() {
    let management = Management::start("admin-edits");
    let access = &management.access("administrator");
    let (base, original) = management.active(access);
    let edited = format!("# Wait for Monday\n{original}");
    fs::write(management.file(), &edited).unwrap();

    let answer = management.ask("PUT", "/config", &[access, &base], &original);
    assert_eq!(answer.status, 409);
    assert_eq!(fs::read_to_string(management.file()).unwrap(), edited);
}

#[test]
fn only_valid_tokens_give_access() {
    let management = Management::start("admin-tokens");
    for path in ["/status", "/config"] {
        assert_eq!(management.ask("GET", path, &[], "").status, 401);
    }
    for header in ["Bearer elisx_0", "Bearer ", "Basic YTpi", "nonsense"] {
        let header = format!("Authorization: {header}");
        let answer = management.ask("PUT", "/config", &[&header], "version = 1");
        assert_eq!(answer.status, 401);
        assert!(answer.headers.contains("www-authenticate: bearer"));
        assert!(answer.headers.contains("cache-control: no-store"));
    }

    let reader = &management.access("read-only");
    assert_eq!(management.ask("GET", "/status", &[reader], "").status, 200);
    let (base, text) = management.active(reader);
    let answer = management.ask("PUT", "/config", &[reader, &base], &text);
    assert_eq!(answer.status, 403);
    assert_eq!(management.ask("GET", "/other", &[reader], "").status, 404);
    assert_eq!(management.ask("PUT", "/status", &[reader], "").status, 405);
    let large = " ".repeat(1024 * 1024 + 1);
    let answer = management.ask("POST", "/config/check", &[reader], &large);
    assert_eq!(answer.status, 413);

    let list = String::from_utf8(management.token(&["list"]).stdout).unwrap();
    assert!(list.starts_with("read-only  read-only  until 2"), "{list}");
    assert!(list.contains("last used 2") && !list.contains("elisx_"));
    let created = management.token(&["create", "short", "read-only"]);
    assert!(
        !String::from_utf8(created.stderr)
            .unwrap()
            .contains("warning")
    );
    let created = management.token(&["create", "long", "read-only", "91"]);
    let message = String::from_utf8(created.stderr).unwrap();
    assert!(
        message.contains("warning: this token is valid for 91 days"),
        "{message}"
    );
    let list = String::from_utf8(management.token(&["list"]).stdout).unwrap();
    assert!(list.contains("never used"), "{list}");
    assert!(management.token(&["delete", "read-only"]).status.success());
    assert_eq!(management.ask("GET", "/status", &[reader], "").status, 401);
    let unknown = management.token(&["create", "a", "king", "1"]);
    assert_eq!(unknown.status.code(), Some(1));
}

#[test]
fn description_is_available() {
    let management = Management::start("admin-openapi");
    let access = &management.access("read-only");
    let answer = management.ask("GET", "/openapi.json", &[access], "");
    assert_eq!(answer.status, 200);
    assert!(answer.headers.contains("content-type: application/json"));
}

#[test]
fn pages_are_delivered_with_a_strict_policy() {
    let management = Management::start("admin-gui");
    let get = |path: &str| {
        let output = Command::new("curl")
            .args(["--silent", "--insecure", "--include"])
            .arg(format!("https://127.0.0.1:{}{path}", management.port))
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    let files = [
        ("/", "text/html"),
        ("/app.js", "text/javascript"),
        ("/app.css", "text/css"),
        ("/icon.svg", "image/svg+xml"),
    ];
    for (path, kind) in files {
        let answer = get(path);
        assert!(answer.starts_with("HTTP/1.1 200"), "{path}: {answer}");
        assert!(answer.contains(&format!("content-type: {kind}")));
        assert!(answer.contains("content-security-policy: default-src 'none';"));
        assert!(answer.contains("frame-ancestors 'none'"));
        assert!(answer.contains("x-content-type-options: nosniff"));
    }
    assert!(get("/").contains("<title>3lisx</title>"));
    assert!(get("/api/v1/status").contains("content-security-policy"));
    for unknown in ["/index.html", "/../config.toml", "/app.js/"] {
        assert!(get(unknown).starts_with("HTTP/1.1 404"), "{unknown}");
    }
}

#[test]
fn server_that_is_gone_is_reported() {
    let mut management = Management::start("admin-alone");
    let access = &management.access("read-only");
    management.server.process.kill().unwrap();
    management.server.process.wait().unwrap();
    let answer = management.ask("GET", "/status", &[access], "");
    assert_eq!(answer.status, 503);
    assert!(!answer.body.contains("control.sock"), "{}", answer.body);
}

#[test]
fn state_is_private_and_kept() {
    let management = Management::start("admin-state");
    let mode = |name: &str| {
        let file = management.state.join(name);
        fs::metadata(file).unwrap().permissions().mode() & 0o777
    };
    assert_eq!(mode(""), 0o700);
    assert_eq!(mode("key.pem"), 0o600);
    assert_eq!(mode("management.db"), 0o600);
    let certificate = fs::read(management.state.join("certificate.pem")).unwrap();
    let start_again = || {
        let output = Command::new(env!("CARGO_BIN_EXE_3lisx"))
            .arg("admin")
            .arg(management.file())
            .env("STATE_DIRECTORY", &management.state)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        String::from_utf8(output.stderr).unwrap()
    };
    let message = start_again();
    assert!(message.contains("cannot listen"), "{message}");
    let allow = |mode| {
        let mode = fs::Permissions::from_mode(mode);
        fs::set_permissions(&management.state, mode).unwrap();
    };
    allow(0o755);
    let message = start_again();
    assert!(message.contains("accessible to other users"), "{message}");
    allow(0o700);
    assert_eq!(
        fs::read(management.state.join("certificate.pem")).unwrap(),
        certificate
    );
}

/// `localhost` and addresses must not be remembered, other programs use them as well.
#[test]
fn exposed_management_is_reported() {
    let local = Management::start("admin-local");
    let access = &local.access("read-only");
    let answer = local.ask("GET", "/status", &[access], "");
    assert!(
        answer.body.contains("\"management_exposed\":false"),
        "{}",
        answer.body
    );
    assert!(!answer.headers.contains("strict-transport-security"));
    let answer = local.ask("GET", "/status", &[access, "Host: admin.example.com"], "");
    assert!(
        answer
            .headers
            .contains("strict-transport-security: max-age=31536000")
    );

    let exposed = Management::start_at("admin-exposed", "0.0.0.0");
    let access = &exposed.access("read-only");
    let answer = exposed.ask("GET", "/status", &[access], "");
    assert!(
        answer.body.contains("\"management_exposed\":true"),
        "{}",
        answer.body
    );
}
