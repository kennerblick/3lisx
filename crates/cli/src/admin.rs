use std::{
    env,
    fs::DirBuilder,
    path::{Path, PathBuf},
    process::ExitCode,
};

use elisx_admin::{Database, Role, serve};
use elisx_proxy::{event, flush};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::runtime::Runtime;

use crate::{
    check::load,
    signals::{Signal, Signals},
};

/// Who did something, in the audit log.
const COMMAND_LINE: &str = "command line";
const DEFAULT_STATE: &str = "/var/lib/3lisx-admin";

/// Serves the management API.
pub fn run(path: &str) -> ExitCode {
    // This process may not read all files that the configuration names.
    let (checked, _) = match load(path, false) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    let Some(admin) = checked.config.admin else {
        return finish(Err(format!("{path} has no section [admin]")));
    };
    let serve = || {
        let state = state()?;
        let runtime = Runtime::new().map_err(|e| e.to_string())?;
        runtime.block_on(async {
            let signals = Signals::new().map_err(|e| e.to_string())?;
            serve(admin.address, Path::new(path), &state, stop(signals)).await
        })?;
        event("stopped", "management");
        flush();
        Ok(())
    };
    finish(serve())
}

pub fn create_token(name: &str, role: &str, days: &str) -> ExitCode {
    with_database(|database| {
        let days = days.parse().map_err(|_| format!("{days:?} is no number"))?;
        let role: Role = role.parse()?;
        let token = database.create_token(name, role, days)?;
        show_note(role);
        eprintln!("This token is not shown again:");
        println!("{token}");
        let action = format!("create token {name}");
        let detail = format!("{role}, {days} days");
        database.record(COMMAND_LINE, &action, true, &detail)
    })
}

pub fn create_user(name: &str, role: &str) -> ExitCode {
    with_database(|database| {
        let role: Role = role.parse()?;
        let password = database.create_user(name, role)?;
        show_note(role);
        show_password(&password);
        let action = format!("create user {name}");
        database.record(COMMAND_LINE, &action, true, &role.to_string())
    })
}

pub fn list_users() -> ExitCode {
    with_database(|database| {
        for user in database.users()? {
            println!("{}  {}", user.name, user.role);
        }
        Ok(())
    })
}

pub fn reset_password(name: &str) -> ExitCode {
    with_database(|database| {
        let password = database.reset_password(name)?;
        show_password(&password.ok_or_else(|| format!("no user {name:?}"))?);
        database.record(COMMAND_LINE, &format!("reset password {name}"), true, "")
    })
}

/// For somebody who has lost the app and the recovery codes.
pub fn remove_second_factor(name: &str) -> ExitCode {
    with_database(|database| {
        if !database.remove_second_factor(name)? {
            return Err(format!("no user {name:?} with a second factor"));
        }
        let action = format!("remove second factor {name}");
        database.record(COMMAND_LINE, &action, true, "")
    })
}

pub fn delete_user(name: &str) -> ExitCode {
    with_database(|database| {
        if !database.delete_user(name)? {
            return Err(format!("no user {name:?}"));
        }
        database.record(COMMAND_LINE, &format!("delete user {name}"), true, "")
    })
}

fn show_note(role: Role) {
    if let Some(note) = role.note() {
        eprintln!("note: the role {role} {note}");
    }
}

fn show_password(password: &str) {
    eprintln!("This password is not shown again:");
    println!("{password}");
}

pub fn list_tokens() -> ExitCode {
    with_database(|database| {
        for token in database.tokens()? {
            let expires = OffsetDateTime::from_unix_timestamp(token.expires);
            let expires = expires.map_err(|e| e.to_string())?;
            let expires = expires.format(&Rfc3339).map_err(|e| e.to_string())?;
            println!("{}  {}  until {expires}", token.name, token.role);
        }
        Ok(())
    })
}

pub fn delete_token(name: &str) -> ExitCode {
    with_database(|database| {
        if !database.delete_token(name)? {
            return Err(format!("no token {name:?}"));
        }
        database.record(COMMAND_LINE, &format!("delete token {name}"), true, "")
    })
}

fn with_database(work: impl FnOnce(&Database) -> Result<(), String>) -> ExitCode {
    finish(state().and_then(|state| work(&Database::open(&state)?)))
}

fn finish(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

async fn stop(mut signals: Signals) {
    while signals.next().await != Signal::Stop {}
}

/// The directory of the database and the certificate. systemd names it in
/// `STATE_DIRECTORY`.
fn state() -> Result<PathBuf, String> {
    let state = env::var_os("STATE_DIRECTORY").unwrap_or_else(|| DEFAULT_STATE.into());
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(&state)
        .map_err(|e| format!("cannot create {state:?}: {e}"))?;
    Ok(state.into())
}
