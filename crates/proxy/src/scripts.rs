use std::{path::Path, sync::Arc};

use hyper::StatusCode;
use tokio::task::spawn_blocking;

use crate::{
    answer::Refusal,
    backend::Upstream,
    files::{is_file, is_hidden},
    routing::RoutePath,
};

/// The scripts that a FastCGI server may run for a route.
pub struct Scripts {
    pub upstream: Arc<Upstream>,
    root: Arc<str>,
    /// Without it, the route is for a single script.
    ending: Option<String>,
}

/// An existing script.
pub struct Script {
    pub root: Arc<str>,
    /// Starts with a slash.
    pub path: String,
}

impl Script {
    pub fn file(&self) -> String {
        format!("{}{}", self.root, self.path)
    }
}

impl Scripts {
    pub fn new(upstream: Arc<Upstream>, root: &str, ending: Option<String>) -> Self {
        Self {
            upstream,
            root: root.trim_end_matches('/').into(),
            ending,
        }
    }

    /// PHP guesses which script is meant if there is no such file, and could run an uploaded
    /// picture for `/a.jpg/x.php`. So it is only asked for files that exist.
    pub async fn find(&self, path: &RoutePath) -> Result<Script, Refusal> {
        let path = path.as_text().filter(|path| self.is_script(path));
        let path = path.ok_or_else(|| not_found("the path does not end with a script"))?;
        let script = Script {
            root: self.root.clone(),
            path: path.into(),
        };
        let exists = {
            let (root, path) = (self.root.clone(), path.trim_start_matches('/').to_owned());
            spawn_blocking(move || is_file(Path::new(&*root), &path)).await
        };
        match exists {
            Ok(true) => Ok(script),
            Ok(false) => Err(not_found("the script does not exist or is no regular file")),
            Err(error) => Err(Refusal::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                error.to_string(),
            )),
        }
    }

    fn is_script(&self, path: &str) -> bool {
        let path = path.to_ascii_lowercase();
        let ending = self.ending.as_deref().unwrap_or_default();
        !path.ends_with('/') && path.ends_with(ending) && !is_hidden(&path)
    }
}

fn not_found(reason: &str) -> Refusal {
    Refusal::new(StatusCode::NOT_FOUND, reason)
}
