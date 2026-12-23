//! The assistant for a move from another web server (ADR-0035). It reads only, until the
//! administrator confirms a step.

mod detect;
mod probe;
mod switch;
mod trial;

use std::{
    fs,
    io::{self, BufRead, ErrorKind, Write},
    path::Path,
    process::{Command, ExitCode},
};

use elisx_config::{Config, replace_file};
use elisx_import::{Import, apache, caddy, haproxy, nginx};
use elisx_tls::{Checked, examine};

use self::{
    detect::{Found, Kind, listening, web_servers},
    switch::Before,
    trial::{Reach, SHIFT},
};

const TARGET: &str = "/etc/3lisx/config.toml";
/// Used when there is a configuration already, which stays untouched.
const BESIDE: &str = "/etc/3lisx/config.migrated.toml";
/// As the management writes it. The rights of the directory decide who can read it.
const CONFIG_MODE: u32 = 0o644;
/// Where the programs of the system are. The assistant runs as root, so a `PATH` of the caller
/// must not decide which `systemctl` runs.
const SYSTEM_PATH: &str = "/usr/sbin:/usr/bin:/sbin:/bin";

/// A program of the system.
fn system(program: &str) -> Command {
    let mut command = Command::new(program);
    command.env("PATH", SYSTEM_PATH);
    command
}

pub fn run() -> ExitCode {
    match Before::recorded() {
        Ok(Some(before)) => return offer_back(&before),
        Ok(None) => {}
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    }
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

    let (checked, problems) = examine(&import.text, true);
    for problem in &problems {
        println!("{problem}");
    }
    if checked.is_none() {
        println!("\n3lisx would refuse this. It can only be written for you to correct.");
    }
    let target = match checked.is_some() && !exists(Path::new(TARGET)) {
        true => TARGET,
        false => BESIDE,
    };
    if !confirm(&format!("Write the result to {target}?")) {
        println!("Nothing was changed.");
        return ExitCode::SUCCESS;
    }
    if target == TARGET && exists(Path::new(TARGET)) {
        eprintln!("error: {TARGET} was created in the meantime, nothing was changed");
        return ExitCode::FAILURE;
    }
    if let Err(e) = replace_file(Path::new(target), import.text.as_bytes(), CONFIG_MODE) {
        eprintln!("error: cannot write {target}: {e}");
        return ExitCode::FAILURE;
    }
    let Some(Checked { config, .. }) = checked else {
        println!("\nWritten. Correct it, then run `3lisx check {target}`.");
        return ExitCode::FAILURE;
    };
    if server.running {
        offer_trial(&server.unit, &import.text, &config);
    }
    match target == TARGET && server.running {
        true => offer_switch(&server.unit, &config),
        false => {
            println!(
                "\nChecked and written. {} keeps running. Next steps: docs/MIGRATION.md, \"Afterwards\".",
                server.unit
            );
            ExitCode::SUCCESS
        }
    }
}

/// Also a link that leads nowhere, or something that cannot be looked at.
fn exists(path: &Path) -> bool {
    !matches!(fs::symlink_metadata(path), Err(e) if e.kind() == ErrorKind::NotFound)
}

fn offer_trial(old: &str, text: &str, config: &Config) {
    if config.acme.is_some() {
        println!("\nA trial next to {old} cannot get automatic certificates, so there is none.");
        return;
    }
    println!(
        "\nThe trial starts 3lisx next to {old}, on every port plus {SHIFT}: 80 becomes 10080, \
         443 becomes 10443. {old} stays as it is."
    );
    if !confirm("Try it?") {
        return;
    }
    let reach = match confirm("Should other machines reach it, too?") {
        true => Reach::Everybody,
        false => Reach::ThisMachine,
    };
    let trial = match trial::shifted(text, reach) {
        Ok(trial) => trial,
        Err(message) => {
            println!("\nNo trial: {message}");
            return;
        }
    };
    let (checked, problems) = examine(&trial, true);
    let Some(checked) = checked else {
        println!("\nNo trial: 3lisx refuses the configuration with the moved addresses.");
        for problem in &problems {
            println!("{problem}");
        }
        return;
    };
    let before = match probe::ask_all(config) {
        Ok(before) => before,
        Err(message) => {
            eprintln!("error: {message}");
            return;
        }
    };
    if let Err(message) = trial::start(&trial) {
        eprintln!("error: {message}");
        trial::stop();
        return;
    }
    match probe::wait_for_same(&checked.config, &before) {
        Ok(()) => println!("In the trial, 3lisx answers every host as {old} does."),
        Err(differences) => println!(
            "In the trial, these hosts answer differently:\n{differences}\n\
             Its log: journalctl --unit 3lisx-trial"
        ),
    }
    let _ = ask(&format!(
        "Try it in a browser, on the ports plus {SHIFT}. Press Enter to end the trial. "
    ));
    trial::stop();
    println!("The trial has ended.");
}

fn offer_switch(old: &str, config: &Config) -> ExitCode {
    println!(
        "\nThe switch stops and disables {old}, then enables and starts 3lisx. If a host then \
         answers differently than now, it switches back at once. Later, `3lisx-migrate` offers \
         to switch back."
    );
    if !confirm("Switch now?") {
        println!("{old} keeps running.");
        return ExitCode::SUCCESS;
    }
    let answers = match probe::ask_all(config) {
        Ok(answers) => answers,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    };
    let before = Before::now(old);
    if let Err(message) = before.record() {
        eprintln!("error: {message}");
        return ExitCode::FAILURE;
    }
    let switched = before
        .switch()
        .and_then(|()| probe::wait_for_same(config, &answers));
    match switched {
        Ok(()) => {
            println!("3lisx answers every host as {old} did.");
            ExitCode::SUCCESS
        }
        Err(problem) => {
            eprintln!("{problem}\nSwitching back to {old} ...");
            go_back(&before)
        }
    }
}

fn offer_back(before: &Before) -> ExitCode {
    let old = &before.old.name;
    println!("3lisx took over from {old} on this machine.");
    if !confirm(&format!("Switch back to {old} as it was before?")) {
        println!("Nothing was changed.");
        return ExitCode::SUCCESS;
    }
    go_back(before)
}

fn go_back(before: &Before) -> ExitCode {
    match before.back() {
        Ok(()) => {
            println!("{} is back as before.", before.old.name);
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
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
            println!("    Name its files yourself: 3lisx-migrate import traefik <file> ...");
        }
    }
    println!("Ports 80 and 443:");
    if programs.is_empty() {
        println!("  free");
    }
    for (port, program) in programs {
        let hint = match program.as_str() {
            "docker-proxy" => {
                " (a container: import its files with 3lisx-migrate import, switch it by hand)"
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

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::{SYSTEM_PATH, system};

    #[test]
    fn programs_of_the_system_do_not_depend_on_the_caller() {
        let command = system("systemctl");
        let path = command.get_envs().find(|(name, _)| *name == "PATH");
        assert_eq!(
            path,
            Some((OsStr::new("PATH"), Some(OsStr::new(SYSTEM_PATH))))
        );
    }
}
