use std::{
    env,
    fs::DirBuilder,
    path::{Path, PathBuf},
    process::ExitCode,
};

use elisx_admin::{Tokens, serve};
use elisx_proxy::event;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::runtime::Runtime;

use crate::{
    check::load,
    signals::{Signal, Signals},
};

const DEFAULT_STATE: &str = "/var/lib/3lisx-admin";

/// Serves the management API.
pub fn run(path: &str) -> ExitCode {
    // This process may not read all files that the configuration names.
    let (config, _) = match load(path, false) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    let Some(admin) = config.admin else {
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
        Ok(())
    };
    finish(serve())
}

pub fn create_token(name: &str, role: &str, days: &str) -> ExitCode {
    with_tokens(|tokens| {
        let days = days.parse().map_err(|_| format!("{days:?} is no number"))?;
        let token = tokens.create(name, role.parse()?, days)?;
        eprintln!("This token is not shown again:");
        println!("{token}");
        Ok(())
    })
}

pub fn list_tokens() -> ExitCode {
    with_tokens(|tokens| {
        for token in tokens.list()? {
            let expires = OffsetDateTime::from_unix_timestamp(token.expires);
            let expires = expires.map_err(|e| e.to_string())?;
            let expires = expires.format(&Rfc3339).map_err(|e| e.to_string())?;
            println!("{}  {}  until {expires}", token.name, token.role);
        }
        Ok(())
    })
}

pub fn delete_token(name: &str) -> ExitCode {
    with_tokens(|tokens| match tokens.delete(name)? {
        true => Ok(()),
        false => Err(format!("no token {name:?}")),
    })
}

fn with_tokens(work: impl FnOnce(&Tokens) -> Result<(), String>) -> ExitCode {
    finish(state().and_then(|state| work(&Tokens::open(&state)?)))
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
