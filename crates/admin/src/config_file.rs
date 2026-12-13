use std::{fs, path::PathBuf};

use axum::http::{HeaderValue, Request, Response, StatusCode, header::IF_MATCH};
use elisx_config::{new_file, rename_file, write_file};
use elisx_control::ask;
use tokio::sync::{Mutex, MutexGuard};

use crate::problem::Problem;

/// The server runs as another user and must be able to read the file. It contains
/// no secrets.
const MODE: u32 = 0o644;

/// The configuration file. One change at a time.
pub struct ConfigFile {
    path: PathBuf,
    changing: Mutex<()>,
}

impl ConfigFile {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            changing: Mutex::new(()),
        }
    }

    /// Waits for a running change. No other begins while the guard exists.
    pub async fn no_changes(&self) -> MutexGuard<'_, ()> {
        self.changing.lock().await
    }

    /// Lets the server check and activate a configuration and then replaces the
    /// file, see ADR-0014. Must not be interrupted.
    pub async fn activate(
        &self,
        text: String,
        base: Option<HeaderValue>,
    ) -> Result<Response<String>, Problem> {
        let _alone = self.no_changes().await;
        self.keep_edits_of_others().await?;
        let new = new_file(&self.path);
        write_file(&new, text.as_bytes(), MODE)
            .map_err(|e| Problem::internal(format!("cannot write {new:?}: {e}")))?;
        let result = ask_core("PUT", "/config", text, base).await;
        if result.is_err() {
            let _ = fs::remove_file(new);
            return result;
        }
        rename_file(&new, &self.path).map_err(|e| {
            Problem::internal(format!(
                "the configuration is only active until the next restart, cannot replace {:?}: {e}",
                self.path
            ))
        })?;
        result
    }

    /// Refuses to go on if somebody has edited the file without activating it.
    async fn keep_edits_of_others(&self) -> Result<(), Problem> {
        let path = &self.path;
        let file = fs::read_to_string(path)
            .map_err(|e| Problem::internal(format!("cannot read {path:?}: {e}")))?;
        let active = ask_core("GET", "/config", String::new(), None).await?;
        if *active.body() == file {
            return Ok(());
        }
        let message = format!("{path:?} contains changes that are not active");
        Err(Problem::new(StatusCode::CONFLICT, message))
    }
}

/// Asks the server. Everything but success becomes a [`Problem`].
pub async fn ask_core(
    method: &str,
    path: &str,
    text: String,
    base: Option<HeaderValue>,
) -> Result<Response<String>, Problem> {
    let mut request = Request::builder().method(method).uri(path);
    if let Some(base) = base {
        request = request.header(IF_MATCH, base);
    }
    let request = request.body(text);
    let request = request.map_err(|e| Problem::internal(e.to_string()))?;
    let response = ask(request)
        .await
        .map_err(|message| Problem::new(StatusCode::SERVICE_UNAVAILABLE, message))?;
    match response.status() {
        StatusCode::OK => Ok(response),
        _ => Err(Problem::from_core(&response)),
    }
}
