mod body;
mod conditions;
mod open;
mod variant;

use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
};

use elisx_config::is_program;
use http_body_util::{Either, Full};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode, Uri,
    header::{
        ACCEPT_RANGES, ALLOW, CONTENT_ENCODING, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, ETAG,
        HeaderName, LAST_MODIFIED, LOCATION, RANGE, VARY, X_CONTENT_TYPE_OPTIONS,
    },
};
use tokio::task::spawn_blocking;

pub use self::{body::FileBody, open::is_file};
use self::{
    conditions::{Selection, Version, is_unmodified, select},
    open::{Found, open},
    variant::{Content, Variant},
};
use crate::{
    answer::{Body, Refusal, error_page, header_value},
    compression,
    routing::RoutePath,
};

/// The only hidden name that is meant for the public (RFC 8615).
const WELL_KNOWN: &str = ".well-known";

/// A directory whose files everybody may read.
pub struct Files {
    root: PathBuf,
    /// The files that stand for a directory, the preferred first.
    index: Vec<String>,
    /// Endings of files that are never delivered.
    programs: Arc<[String]>,
}

impl Files {
    pub fn new(root: &str, index: &[String], programs: Arc<[String]>) -> Self {
        Self {
            root: root.into(),
            index: index.into(),
            programs,
        }
    }

    /// The program that stands for a directory, if there is no page before it.
    pub async fn program_for(&self, path: &RoutePath) -> Result<Option<String>, Refusal> {
        let is_program = |name: &String| is_program(name, &self.programs);
        if !self.index.iter().any(is_program) {
            return Ok(None);
        }
        let Some(directory) = file_name(path).filter(|name| is_directory(name)) else {
            return Ok(None);
        };
        let (root, index) = (self.root.clone(), self.index.clone());
        let found = spawn_blocking(move || {
            let exists = |name: &String| is_file(&root, &format!("{directory}{name}"));
            index.into_iter().find(exists)
        });
        let found = found.await.map_err(|e| failure(e.to_string()))?;
        Ok(found.filter(is_program))
    }

    /// The files that can be meant, the preferred first.
    fn candidates(&self, name: String) -> Vec<String> {
        match is_directory(&name) {
            true => self
                .index
                .iter()
                .map(|index| format!("{name}{index}"))
                .collect(),
            false => vec![name],
        }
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
        let (names, programs) = (self.candidates(name), self.programs.clone());
        let root = self.root.clone();
        let is_head = request.method() == Method::HEAD;
        let headers = request.headers().clone();
        // One task for everything, because each change of the thread costs more than
        // reading a small file.
        let response = spawn_blocking(move || {
            let (name, found) = open_first(&root, names, &programs)?;
            match found {
                Found::File(file) => answer(&root, is_head, &headers, &name, file).map(Some),
                Found::Directory => Ok(None),
            }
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

/// The first file that exists. The source code of programs is never opened.
fn open_first(
    root: &Path,
    names: Vec<String>,
    programs: &[String],
) -> Result<(String, Found), Refusal> {
    let mut missing = not_found("no index");
    for name in names {
        let file = name.rsplit('/').next().unwrap_or_default();
        if is_program(file, programs) {
            missing = not_found("the source code of programs is not delivered");
            continue;
        }
        match open(root, &name) {
            Ok(found) => return Ok((name, found)),
            Err(refusal) if refusal.is_not_found() => missing = refusal,
            Err(refusal) => return Err(refusal),
        }
    }
    Err(missing)
}

fn is_directory(name: &str) -> bool {
    name.is_empty() || name.ends_with('/')
}

/// The path below the root. `None` for names that are never served.
fn file_name(path: &RoutePath) -> Option<String> {
    let path = path.as_text()?.trim_start_matches('/');
    (!is_hidden(path)).then(|| path.to_owned())
}

pub fn is_hidden(path: &str) -> bool {
    let mut names = path.trim_start_matches('/').split('/').enumerate();
    names.any(|(i, name)| name.starts_with('.') && !(i == 0 && name == WELL_KNOWN))
}

fn answer(
    root: &Path,
    is_head: bool,
    headers: &HeaderMap,
    name: &str,
    file: File,
) -> Result<Response<Body>, Refusal> {
    let metadata = file.metadata().map_err(|e| failure(e.to_string()))?;
    let kind = content_type(name);
    let is_worth_it = compression::is_worth_it(&kind);
    // Parts are counted in the original, so they stay uncompressed.
    if is_worth_it
        && !headers.contains_key(RANGE)
        && let Some(variant) = variant::find(root, headers, name, &file, &metadata)?
    {
        return answer_compressed(is_head, headers, &kind, variant);
    }

    let version = Version::of(&metadata);
    let mut response = Response::new(Either::Left(Full::default()));
    if is_worth_it {
        set(&mut response, VARY, "accept-encoding")?;
    }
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
    set(&mut response, CONTENT_TYPE, &kind)?;
    set(&mut response, X_CONTENT_TYPE_OPTIONS, "nosniff")?;
    if !is_head {
        let body = FileBody::new(file, part).map_err(|e| failure(e.to_string()))?;
        *response.body_mut() = Either::Right(Either::Right(body));
    }
    Ok(response)
}

fn answer_compressed(
    is_head: bool,
    headers: &HeaderMap,
    kind: &str,
    variant: Variant,
) -> Result<Response<Body>, Refusal> {
    let mut response = Response::new(Either::Left(Full::default()));
    set(&mut response, VARY, "accept-encoding")?;
    set(&mut response, ETAG, &variant.version.tag)?;
    set(&mut response, LAST_MODIFIED, &variant.version.modified())?;
    if is_unmodified(headers, &variant.version) {
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        return Ok(response);
    }
    set(&mut response, CONTENT_ENCODING, variant.coding.name())?;
    set(
        &mut response,
        CONTENT_LENGTH,
        &variant.content.size().to_string(),
    )?;
    set(&mut response, CONTENT_TYPE, kind)?;
    set(&mut response, X_CONTENT_TYPE_OPTIONS, "nosniff")?;
    if !is_head {
        *response.body_mut() = match variant.content {
            Content::Memory(data) => Either::Left(Full::new(data.into())),
            Content::Stored(file, size) => {
                let body = FileBody::new(file, 0..size).map_err(|e| failure(e.to_string()))?;
                Either::Right(Either::Right(body))
            }
        };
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
            ("/", ""),
            ("/a/", "a/"),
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
