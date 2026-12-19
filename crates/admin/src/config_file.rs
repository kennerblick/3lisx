use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

use axum::http::{HeaderValue, Request, Response, StatusCode, header::IF_MATCH};
use elisx_config::{new_file, rename_file, write_file};
use elisx_control::{COMMENT, USER};
use tokio::sync::{Mutex, MutexGuard};

use crate::{core, problem::Problem};

/// The server runs as another user and must be able to read the file. It contains
/// no secrets.
const MODE: u32 = 0o644;
const LONGEST_COMMENT: usize = 200;

/// The configuration file. One change at a time.
pub struct ConfigFile {
    path: PathBuf,
    changing: Mutex<()>,
}

/// A configuration that somebody wants to activate.
pub struct Change {
    text: String,
    /// The version it is based on.
    base: Option<HeaderValue>,
    user: HeaderValue,
    comment: HeaderValue,
}

impl Change {
    pub fn new(
        text: String,
        base: Option<HeaderValue>,
        user: &str,
        comment: &str,
    ) -> Result<Self, Problem> {
        let bad = |message: &str| Problem::new(StatusCode::BAD_REQUEST, message);
        if comment.chars().count() > LONGEST_COMMENT {
            return Err(bad("the comment is longer than 200 characters"));
        }
        Ok(Self {
            text,
            base,
            user: HeaderValue::from_str(user).map_err(|_| bad("invalid name"))?,
            comment: HeaderValue::from_bytes(comment.as_bytes())
                .map_err(|_| bad("the comment must be one line"))?,
        })
    }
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
    pub async fn activate(&self, change: Change) -> Result<Response<String>, Problem> {
        let _alone = self.no_changes().await;
        let _locked = lock_directory(&self.path)?;
        self.keep_edits_of_others().await?;
        let new = new_file(&self.path);
        write_file(&new, change.text.as_bytes(), MODE)
            .map_err(|e| Problem::internal(format!("cannot write {new:?}: {e}")))?;
        let mut request = Request::put("/config")
            .header(USER, change.user)
            .header(COMMENT, change.comment);
        if let Some(base) = change.base {
            request = request.header(IF_MATCH, base);
        }
        let result = core::send(request, change.text).await;
        if result.is_err() {
            let _ = fs::remove_file(new);
            return result;
        }
        rename_file(&new, &self.path).map_err(|e| {
            let message = format!(
                "the configuration is only active until the next restart, cannot replace {:?}: {e}",
                self.path
            );
            // Not only for the log: the administrator who wanted it has to know.
            Problem::new(StatusCode::INTERNAL_SERVER_ERROR, message)
        })?;
        result
    }

    /// Refuses to go on if somebody has edited the file without activating it.
    async fn keep_edits_of_others(&self) -> Result<(), Problem> {
        let path = &self.path;
        let file = fs::read_to_string(path)
            .map_err(|e| Problem::internal(format!("cannot read {path:?}: {e}")))?;
        let active = core::get("/config").await?;
        if *active.body() == file {
            return Ok(());
        }
        let message = format!("{path:?} contains changes that are not active");
        Err(Problem::new(StatusCode::CONFLICT, message))
    }
}

/// The API and the command line are different processes. The lock ends with the file.
fn lock_directory(path: &Path) -> Result<File, Problem> {
    let directory = match path.parent() {
        Some(directory) if directory != Path::new("") => directory,
        _ => Path::new("."),
    };
    let lock = File::open(directory)
        .map_err(|e| Problem::internal(format!("cannot open {directory:?}: {e}")))?;
    let message = format!("another program is changing {path:?}");
    lock.try_lock()
        .map_err(|_| Problem::new(StatusCode::CONFLICT, message))?;
    Ok(lock)
}
