mod body;
mod conditions;
mod identity;
mod open;
mod variant;

use std::{
    fs::{File, Metadata},
    io,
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

pub use self::{body::FileBody, open::is_file, variant::Compressor};
use self::{
    conditions::{Selection, Version, is_unmodified, select},
    open::{Found, open},
    variant::{Content, Variant},
};
use crate::{
    answer::{Body, Refusal, error_page, header_value},
    blocking::blocking,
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
    compressor: Arc<Compressor>,
}

impl Files {
    pub fn new(
        root: &str,
        index: &[String],
        programs: Arc<[String]>,
        compressor: Arc<Compressor>,
    ) -> Self {
        Self {
            root: root.into(),
            index: index.into(),
            programs,
            compressor,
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
        let found = blocking(move || {
            let exists = |name: &String| is_file(&root, &format!("{directory}{name}"));
            index.into_iter().find(exists)
        });
        Ok(found.await?.filter(is_program))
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
        let names = self.candidates(name);
        let root = self.root.clone();
        let question = Question {
            is_head: request.method() == Method::HEAD,
            headers: request.headers().clone(),
            programs: self.programs.clone(),
            compressor: self.compressor.clone(),
        };
        // One task for everything, because each change of the thread costs more than
        // reading a small file.
        let response = blocking(move || {
            let (name, found) = open_first(&root, names, &question.programs)?;
            match found {
                Found::File(file) => question.answer(&root, &name, file).map(Some),
                Found::Directory => Ok(None),
            }
        });
        match response.await?? {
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
        match open(root, &name, programs) {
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

/// What the answer depends on besides the file.
struct Question {
    is_head: bool,
    headers: HeaderMap,
    programs: Arc<[String]>,
    compressor: Arc<Compressor>,
}

impl Question {
    fn answer(&self, root: &Path, name: &str, file: File) -> Result<Response<Body>, Refusal> {
        let metadata = file.metadata().map_err(|e| failure(e.to_string()))?;
        let kind = content_type(name);
        let is_worth_it = compression::is_worth_it(&kind);
        // Parts are counted in the original, so they stay uncompressed.
        if is_worth_it
            && !self.headers.contains_key(RANGE)
            && let Some(variant) = variant::find(root, self, name, &metadata)
            && let Some(response) = self.answer_compressed(&kind, variant, &file, &metadata)?
        {
            return Ok(response);
        }

        let version = Version::of(&metadata);
        let mut response = with_version(&version, is_worth_it)?;
        if is_unmodified(&self.headers, &version) {
            *response.status_mut() = StatusCode::NOT_MODIFIED;
            return Ok(response);
        }

        let size = metadata.len();
        let selection = if self.is_head {
            Selection::Everything
        } else {
            select(&self.headers, &version, size)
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
        if !self.is_head {
            let body = FileBody::new(file, part).map_err(|e| failure(e.to_string()))?;
            *response.body_mut() = Either::Right(Either::Right(body));
        }
        Ok(response)
    }

    /// `None` if the file cannot be compressed right now. Compressing comes last, because it
    /// costs the most.
    fn answer_compressed(
        &self,
        kind: &str,
        variant: Variant,
        file: &File,
        metadata: &Metadata,
    ) -> Result<Option<Response<Body>>, Refusal> {
        let mut response = with_version(&variant.version, true)?;
        if is_unmodified(&self.headers, &variant.version) {
            *response.status_mut() = StatusCode::NOT_MODIFIED;
            return Ok(Some(response));
        }
        let problem = |e: io::Error| failure(e.to_string());
        let (coding, compressor) = (variant.coding, &self.compressor);
        let (size, body) = match variant.content {
            Content::Stored(file, size) => {
                let body = FileBody::new(file, 0..size).map_err(problem)?;
                (Some(size), Either::Right(Either::Right(body)))
            }
            Content::OnDemand if self.is_head => {
                let size = compressor.kept(metadata, coding);
                (size.map(|data| data.len() as u64), nothing())
            }
            Content::OnDemand => {
                let data = compressor.compress(file, metadata, coding);
                let Some(data) = data.map_err(problem)? else {
                    return Ok(None);
                };
                (Some(data.len() as u64), Either::Left(Full::new(data)))
            }
        };
        set(&mut response, CONTENT_ENCODING, coding.name())?;
        set(&mut response, CONTENT_TYPE, kind)?;
        set(&mut response, X_CONTENT_TYPE_OPTIONS, "nosniff")?;
        if let Some(size) = size {
            set(&mut response, CONTENT_LENGTH, &size.to_string())?;
        }
        if !self.is_head {
            *response.body_mut() = body;
        }
        Ok(Some(response))
    }
}

/// Everything that also belongs to status 304.
fn with_version(version: &Version, varies: bool) -> Result<Response<Body>, Refusal> {
    let mut response = Response::new(nothing());
    if varies {
        set(&mut response, VARY, "accept-encoding")?;
    }
    set(&mut response, ETAG, &version.tag)?;
    set(&mut response, LAST_MODIFIED, &version.modified())?;
    Ok(response)
}

fn nothing() -> Body {
    Either::Left(Full::default())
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
    let mut response = Response::new(nothing());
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
    use std::io::Read;

    use hyper::header::{ACCEPT_ENCODING, HeaderValue, IF_NONE_MATCH};

    use super::*;
    use crate::compression::Coding;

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

    #[cfg(unix)]
    mod compressed {
        use std::{
            fs,
            thread::sleep,
            time::{Duration, SystemTime},
        };

        use http_body_util::BodyExt;

        use super::*;

        /// After it, a change is old enough to keep the result.
        const LATER: Duration = Duration::from_millis(3100);
        const NAME: &str = "a.css";

        struct Disk {
            root: PathBuf,
            compressor: Arc<Compressor>,
        }

        impl Disk {
            fn new(name: &str) -> Self {
                let id = std::process::id();
                let root = std::env::temp_dir().join(format!("elisx-variants-{name}-{id}"));
                fs::create_dir_all(&root).unwrap();
                Self {
                    root,
                    compressor: Arc::default(),
                }
            }

            fn write(&self, name: &str, letter: &str, modified: SystemTime) {
                fs::write(self.root.join(name), letter.repeat(100_000)).unwrap();
                let file = File::options().write(true).open(self.root.join(name));
                file.unwrap().set_modified(modified).unwrap();
            }

            fn ask(&self, is_head: bool, known: Option<&HeaderValue>) -> Response<Body> {
                let mut headers = HeaderMap::new();
                headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("br"));
                if let Some(tag) = known {
                    headers.insert(IF_NONE_MATCH, tag.clone());
                }
                let question = Question {
                    is_head,
                    headers,
                    programs: Arc::default(),
                    compressor: self.compressor.clone(),
                };
                let file = File::open(self.root.join(NAME)).unwrap();
                question.answer(&self.root, NAME, file).ok().unwrap()
            }

            fn kept(&self) -> Option<hyper::body::Bytes> {
                let metadata = fs::metadata(self.root.join(NAME)).unwrap();
                self.compressor.kept(&metadata, Coding::Brotli)
            }
        }

        impl Drop for Disk {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.root);
            }
        }

        async fn content(response: Response<Body>) -> String {
            assert_eq!(response.headers()[CONTENT_ENCODING], "br");
            let body = response
                .into_body()
                .collect()
                .await
                .ok()
                .unwrap()
                .to_bytes();
            let mut text = String::new();
            brotli::Decompressor::new(&body[..], 4096)
                .read_to_string(&mut text)
                .unwrap();
            text
        }

        #[tokio::test]
        async fn files_are_compressed_once_and_only_if_needed() {
            let disk = Disk::new("once");
            let now = SystemTime::now();
            disk.write(NAME, "a", now);
            sleep(LATER);

            let head = disk.ask(true, None);
            assert_eq!(head.status(), StatusCode::OK);
            let same = disk.ask(false, Some(&head.headers()[ETAG]));
            assert_eq!(same.status(), StatusCode::NOT_MODIFIED);
            assert!(disk.kept().is_none(), "compressed without need");

            assert_eq!(content(disk.ask(false, None)).await, "a".repeat(100_000));
            let first = disk.kept().unwrap();
            assert_eq!(content(disk.ask(false, None)).await, "a".repeat(100_000));
            assert_eq!(
                disk.kept().unwrap().as_ptr(),
                first.as_ptr(),
                "compressed again"
            );
            let head = disk.ask(true, None);
            assert_eq!(head.headers()[CONTENT_LENGTH], first.len().to_string());

            // A change that leaves size and time, also by exchanging the file.
            disk.write(NAME, "b", now);
            assert_eq!(content(disk.ask(false, None)).await, "b".repeat(100_000));
            disk.write("new", "c", now);
            fs::rename(disk.root.join("new"), disk.root.join(NAME)).unwrap();
            sleep(LATER);
            assert_eq!(content(disk.ask(false, None)).await, "c".repeat(100_000));
        }

        /// Another change at the same moment would not be noticed.
        #[tokio::test]
        async fn a_file_that_has_just_changed_is_not_kept() {
            let disk = Disk::new("fresh");
            disk.write(NAME, "a", SystemTime::now());
            assert_eq!(content(disk.ask(false, None)).await, "a".repeat(100_000));
            assert!(disk.kept().is_none());
        }

        #[test]
        fn without_time_to_compress_the_original_is_sent() {
            let disk = Disk::new("busy");
            disk.write(NAME, "a", SystemTime::now());
            let _places = disk.compressor.all_places();
            let response = disk.ask(false, None);
            assert_eq!(response.status(), StatusCode::OK);
            assert!(!response.headers().contains_key(CONTENT_ENCODING));
            assert_eq!(response.headers()[CONTENT_LENGTH], "100000");
            assert_eq!(response.headers()[VARY], "accept-encoding");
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
