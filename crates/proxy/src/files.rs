mod body;
mod conditions;
mod open;

use std::{fs::File, path::PathBuf};

use http_body_util::{Either, Full};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode, Uri,
    header::{
        ACCEPT_RANGES, ALLOW, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, ETAG, HeaderName,
        LAST_MODIFIED, LOCATION, X_CONTENT_TYPE_OPTIONS,
    },
};
use tokio::task::spawn_blocking;

pub use self::body::FileBody;
use self::{
    conditions::{Selection, Version, is_unmodified, select},
    open::{Found, open},
};
use crate::{
    handler::{Body, Refusal, error_page, header_value},
    routing::RoutePath,
};

const INDEX: &str = "index.html";
/// The only hidden name that is meant for the public (RFC 8615).
const WELL_KNOWN: &str = ".well-known";

/// A directory whose files everybody may read.
pub struct Files {
    root: PathBuf,
}

impl Files {
    pub fn new(root: &str) -> Self {
        Self { root: root.into() }
    }

    pub async fn respond<B>(
        &self,
        request: &Request<B>,
        path: &RoutePath,
    ) -> Result<Response<Body>, Refusal> {
        if !matches!(*request.method(), Method::GET | Method::HEAD) {
            let mut response = error_page(StatusCode::METHOD_NOT_ALLOWED, false);
            set(&mut response, ALLOW, "GET, HEAD")?;
            return Ok(response);
        }
        let name = file_name(path).ok_or_else(|| not_found("not a public name"))?;
        let root = self.root.clone();
        let is_head = request.method() == Method::HEAD;
        let headers = request.headers().clone();
        // One task for everything, because each change of the thread costs more than
        // reading a small file.
        let response = spawn_blocking(move || match open(&root, &name)? {
            Found::File(file) => answer(is_head, &headers, &name, file).map(Some),
            Found::Directory => Ok(None),
        });
        match response.await.map_err(|e| failure(e.to_string()))?? {
            Some(response) => Ok(response),
            None if request.uri().path().ends_with('/') => {
                Err(not_found("the index is a directory"))
            }
            None => add_slash(request.uri()),
        }
    }
}

/// The path below the root. `None` for names that are never served.
fn file_name(path: &RoutePath) -> Option<String> {
    let path = path.as_text()?.trim_start_matches('/');
    let hidden = path
        .split('/')
        .enumerate()
        .any(|(i, name)| name.starts_with('.') && !(i == 0 && name == WELL_KNOWN));
    if hidden {
        return None;
    }
    let is_directory = path.is_empty() || path.ends_with('/');
    Some(format!("{path}{}", if is_directory { INDEX } else { "" }))
}

fn answer(
    is_head: bool,
    headers: &HeaderMap,
    name: &str,
    file: File,
) -> Result<Response<Body>, Refusal> {
    let metadata = file.metadata().map_err(|e| failure(e.to_string()))?;
    let version = Version::of(&metadata);
    let mut response = Response::new(Either::Left(Full::default()));
    set(&mut response, ETAG, &version.tag)?;
    set(&mut response, LAST_MODIFIED, &version.modified())?;
    if is_unmodified(headers, &version) {
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        return Ok(response);
    }

    let size = metadata.len();
    let selection = if is_head {
        Selection::Everything
    } else {
        select(headers, &version, size)
    };
    let part = match selection {
        Selection::Everything => 0..size,
        Selection::Part(part) => {
            let last = part.end - 1;
            *response.status_mut() = StatusCode::PARTIAL_CONTENT;
            let range = format!("bytes {}-{last}/{size}", part.start);
            set(&mut response, CONTENT_RANGE, &range)?;
            part
        }
        Selection::Nothing => {
            let mut response = error_page(StatusCode::RANGE_NOT_SATISFIABLE, false);
            set(&mut response, CONTENT_RANGE, &format!("bytes */{size}"))?;
            return Ok(response);
        }
    };
    set(&mut response, ACCEPT_RANGES, "bytes")?;
    set(
        &mut response,
        CONTENT_LENGTH,
        &(part.end - part.start).to_string(),
    )?;
    set(&mut response, CONTENT_TYPE, &content_type(name))?;
    set(&mut response, X_CONTENT_TYPE_OPTIONS, "nosniff")?;
    if !is_head {
        let body = FileBody::new(file, part).map_err(|e| failure(e.to_string()))?;
        *response.body_mut() = Either::Right(Either::Right(body));
    }
    Ok(response)
}

fn content_type(name: &str) -> String {
    let known = mime_guess::from_path(name).first_raw();
    let kind = known.unwrap_or("application/octet-stream");
    let charset = if kind.starts_with("text/") {
        "; charset=utf-8"
    } else {
        ""
    };
    format!("{kind}{charset}")
}

/// Links in an index only work if the address of its directory ends with a slash.
/// The target is relative, so that it cannot lead to another host.
fn add_slash(uri: &Uri) -> Result<Response<Body>, Refusal> {
    let name = uri.path().rsplit('/').next().unwrap_or_default();
    let query = uri.query().map(|q| format!("?{q}")).unwrap_or_default();
    let mut response = Response::new(Either::Left(Full::default()));
    *response.status_mut() = StatusCode::TEMPORARY_REDIRECT;
    set(&mut response, LOCATION, &format!("./{name}/{query}"))?;
    Ok(response)
}

fn set(response: &mut Response<Body>, name: HeaderName, value: &str) -> Result<(), Refusal> {
    response.headers_mut().insert(name, header_value(value)?);
    Ok(())
}

fn not_found(reason: impl Into<String>) -> Refusal {
    Refusal::new(StatusCode::NOT_FOUND, reason)
}

fn failure(reason: impl Into<String>) -> Refusal {
    Refusal::new(StatusCode::INTERNAL_SERVER_ERROR, reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_files() {
        let name = |path| file_name(&RoutePath::parse(path).unwrap());
        for (path, expected) in [
            ("/", "index.html"),
            ("/a/", "a/index.html"),
            ("//a//b.txt", "a/b.txt"),
            ("/a%20b", "a b"),
            ("/.well-known/security.txt", ".well-known/security.txt"),
        ] {
            assert_eq!(name(path).as_deref(), Some(expected), "{path}");
        }
        for path in [
            "/.git/config",
            "/a/.env",
            "/%2eenv",
            "/a/.well-known/x",
            "/a%2Fb",
            "/%ff",
        ] {
            assert_eq!(name(path), None, "{path}");
        }
    }

    #[test]
    fn content_types() {
        for (name, expected) in [
            ("a.html", "text/html; charset=utf-8"),
            ("a.JS", "text/javascript; charset=utf-8"),
            ("a.png", "image/png"),
            ("a", "application/octet-stream"),
        ] {
            assert_eq!(content_type(name), expected);
        }
    }
}
