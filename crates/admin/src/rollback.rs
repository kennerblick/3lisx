use std::path::Path;

use axum::http::{Response, header::ETAG};

use crate::{
    config_file::{Change, ConfigFile},
    core,
    problem::Problem,
};

/// Appears in the history in place of the name of a user or token.
pub const COMMAND_LINE: &str = "command-line";

/// Returns to an earlier version, with the same checks as any other change. The answer is
/// that of the server.
pub async fn roll_back(
    file: &Path,
    version: &str,
    comment: &str,
) -> Result<Response<String>, Problem> {
    let text = core::version(version).await?.into_body();
    let active = core::get("/config").await?;
    let base = active.headers().get(ETAG).cloned();
    let change = Change::new(text, base, COMMAND_LINE, comment)?;
    ConfigFile::new(file.into()).activate(change).await
}
