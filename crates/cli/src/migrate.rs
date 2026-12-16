//! The assistant for a move from another web server (ADR-0035). It reads only, until the
//! administrator confirms a step.

mod detect;

use std::{
    fs,
    io::{self, BufRead, Write},
    path::Path,
    process::ExitCode,
};

use elisx_import::{Import, apache, caddy, haproxy, nginx};

use self::detect::{Found, Kind, listening, web_servers};
use crate::check::examine;

const TARGET: &str = "/etc/3lisx/config.toml";
/// Used when there is a configuration already, which stays untouched.
const BESIDE: &str = "/etc/3lisx/config.migrated.toml";

pub fn run() -> ExitCode {
    let servers = web_servers();
    let programs = listening();
    describe(&servers, &programs);
    let usable: Vec<&Found> = servers
        .iter()
        .filter(|server| server.kind != Kind::Traefik && server.config.is_some())
        .collect();
    let Some(server) = choose(&usable) else {
        println!("\nNo web server found whose configuration 3lisx can take over.");
        return ExitCode::SUCCESS;
    };
    let Some(config) = &server.config else {
        return ExitCode::FAILURE;
    };

    println!("\nImporting {} ...", config.display());
    let import = match import(server.kind, config) {
        Ok(import) => import,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    };
    for note in &import.notes {
        println!("{note}");
    }
    println!(
        "\n{} sites can be used, {} are commented out and need your decision.",
        import.active_sites, import.inactive_sites
    );
    if import.active_sites == 0 {
        println!("Nothing to write.");
        return ExitCode::FAILURE;
    }

    let target = if Path::new(TARGET).exists() {
        BESIDE
    } else {
        TARGET
    };
    if !confirm(&format!("Write the result to {target}?")) {
        println!("Nothing was changed.");
        return ExitCode::SUCCESS;
    }
    if let Err(e) = fs::write(target, &import.text) {
        eprintln!("error: cannot write {target}: {e}");
        return ExitCode::FAILURE;
    }
    let (checked, problems) = examine(&import.text, true);
    for problem in &problems {
        println!("{problem}");
    }
    if checked.is_none() {
        println!("\nWritten, but 3lisx would refuse it. Correct {target}, then `3lisx check`.");
        return ExitCode::FAILURE;
    }
    println!(
        "\nWritten and checked. {} keeps running. Next steps: docs/MIGRATION.md, \"Afterwards\".",
        server.unit
    );
    ExitCode::SUCCESS
}

fn describe(servers: &[Found], programs: &[(u16, String)]) {
    println!("Web servers that systemd knows:");
    if servers.is_empty() {
        println!("  none");
    }
    for server in servers {
        let state = match (server.running, server.enabled) {
            (true, true) => "running, enabled",
            (true, false) => "running",
            (false, true) => "stopped, enabled",
            (false, false) => "stopped",
        };
        let config = server
            .config
            .as_ref()
            .map_or("configuration not found".into(), |c| {
                c.display().to_string()
            });
        println!("  {}: {state}, {config}", server.unit);
        if server.kind == Kind::Traefik {
            println!("    Name its files yourself: 3lisx import traefik <file> ...");
        }
    }
    println!("Ports 80 and 443:");
    if programs.is_empty() {
        println!("  free");
    }
    for (port, program) in programs {
        let hint = match program.as_str() {
            "docker-proxy" => {
                " (a container: import its files with 3lisx import, switch it by hand)"
            }
            _ => "",
        };
        println!("  {port}: {program}{hint}");
    }
}

fn choose<'a>(servers: &[&'a Found]) -> Option<&'a Found> {
    match servers {
        [] => None,
        [only] => Some(only),
        several => {
            println!();
            for (number, server) in several.iter().enumerate() {
                println!("  {}) {}", number + 1, server.unit);
            }
            let answer = ask("Which one should be taken over? Number: ")?;
            let number: usize = answer.trim().parse().ok()?;
            several.get(number.checked_sub(1)?).copied()
        }
    }
}

fn import(kind: Kind, config: &Path) -> Result<Import, String> {
    match kind {
        Kind::Nginx => nginx::import(config),
        Kind::Apache => apache::import(config),
        Kind::Caddy => caddy::import(config),
        Kind::Haproxy => haproxy::import(&[config]),
        Kind::Traefik => Err("Traefik is only reported".into()),
    }
}

fn confirm(question: &str) -> bool {
    ask(&format!("{question} [y/N] ")).is_some_and(|answer| answer.trim().eq_ignore_ascii_case("y"))
}

/// `None` without an answer, for example without a terminal.
fn ask(question: &str) -> Option<String> {
    print!("{question}");
    io::stdout().flush().ok()?;
    let mut answer = String::new();
    let read = io::stdin().lock().read_line(&mut answer).ok()?;
    (read > 0).then_some(answer)
}
