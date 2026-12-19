use std::{
    env,
    fs::DirBuilder,
    path::{Path, PathBuf},
    process::ExitCode,
};

use elisx_admin::{Database, RECOMMENDED_DAYS, Role, serve};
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

pub fn create_token(name: &str, role: &str, days: Option<&str>) -> ExitCode {
    let wanted = || {
        let days = days.map_or(Ok(RECOMMENDED_DAYS), str::parse);
        let days = days.map_err(|_| "the days are no number")?;
        Ok::<_, String>((role.parse::<Role>()?, days))
    };
    let (role, days) = match wanted() {
        Ok(wanted) => wanted,
        Err(message) => return finish(Err(message)),
    };
    let detail = format!("{role}, {days} days");
    change(&format!("create token {name}"), &detail, |database| {
        let token = database.create_token(name, role, days)?;
        show_note(role);
        if days > RECOMMENDED_DAYS {
            eprintln!(
                "warning: this token is valid for {days} days, whoever finds it has access for \
                 that long. {RECOMMENDED_DAYS} days or less are better"
            );
        }
        eprintln!("This token is not shown again:");
        println!("{token}");
        Ok(())
    })
}

pub fn create_user(name: &str, role: &str) -> ExitCode {
    let role: Role = match role.parse() {
        Ok(role) => role,
        Err(message) => return finish(Err(message)),
    };
    change(&format!("create user {name}"), role, |database| {
        let password = database.create_user(name, role)?;
        show_note(role);
        show_password(&password);
        Ok(())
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
    change(&format!("reset password {name}"), "", |database| {
        let password = database.reset_password(name)?;
        show_password(&password.ok_or_else(|| format!("no user {name:?}"))?);
        Ok(())
    })
}

/// For somebody who has lost the app and the recovery codes.
pub fn remove_second_factor(name: &str) -> ExitCode {
    change(&format!("remove second factor {name}"), "", |database| {
        let removed = database.remove_second_factor(name, "")?;
        must_exist(removed, || format!("user {name:?} with a second factor"))
    })
}

pub fn delete_user(name: &str) -> ExitCode {
    change(&format!("delete user {name}"), "", |database| {
        must_exist(database.delete_user(name)?, || format!("user {name:?}"))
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
            let expires = to_text(token.expires)?;
            let used = match token.used {
                Some(time) => format!("last used {}", to_text(time)?),
                None => "never used".into(),
            };
            println!("{}  {}  until {expires}  {used}", token.name, token.role);
        }
        Ok(())
    })
}

pub fn delete_token(name: &str) -> ExitCode {
    change(&format!("delete token {name}"), "", |database| {
        must_exist(database.delete_token(name)?, || format!("token {name:?}"))
    })
}

fn must_exist(found: bool, what: impl FnOnce() -> String) -> Result<(), String> {
    match found {
        true => Ok(()),
        false => Err(format!("no {}", what())),
    }
}

fn to_text(time: i64) -> Result<String, String> {
    let time = OffsetDateTime::from_unix_timestamp(time).map_err(|e| e.to_string())?;
    time.format(&Rfc3339).map_err(|e| e.to_string())
}

/// Nothing changes without an entry in the audit log.
fn change(
    action: &str,
    detail: impl ToString,
    work: impl FnOnce(&Database) -> Result<(), String>,
) -> ExitCode {
    with_database(|database| {
        let entry = database.begin(COMMAND_LINE, action)?;
        let result = work(database);
        let detail = match &result {
            Ok(()) => detail.to_string(),
            Err(message) => message.clone(),
        };
        database.finish(entry, result.is_ok(), &detail)?;
        result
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
