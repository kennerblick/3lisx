use std::{
    env,
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use aws_lc_rs::digest::{SHA256, digest};
use elisx_config::replace_file;
use serde_json::{Value, json};

use crate::service::now;

const DEFAULT_STATE: &str = "/var/lib/3lisx";
/// Enough of a version for people to recognise it.
pub const SHORT: usize = 12;

/// Every configuration that has been active. Each one is a file named after its
/// SHA-256 hash, `activations` lists when they became active.
pub struct History {
    directory: PathBuf,
}

struct Activation {
    time: String,
    version: String,
    origin: Origin,
}

/// Who activated a configuration and why, as far as it is known.
#[derive(Default)]
pub struct Origin {
    /// Without spaces.
    pub user: String,
    /// One line.
    pub comment: String,
}

/// Lists all activations, or prints one version.
pub fn show(version: Option<&str>) -> ExitCode {
    let history = History::open();
    let result = match version {
        Some(start) => history.read(start),
        None => history.list(),
    };
    match result {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
    }
}

impl History {
    /// systemd names the directory of a service in `STATE_DIRECTORY`.
    pub fn open() -> Self {
        let state = env::var_os("STATE_DIRECTORY").unwrap_or_else(|| DEFAULT_STATE.into());
        Self {
            directory: Path::new(&state).join("versions"),
        }
    }

    /// Records that this configuration is active now, unless it was already.
    pub fn record(&self, text: &str, origin: &Origin) -> Result<(), String> {
        let version = version_of(text);
        let activations = self.activations()?;
        if activations.last().is_some_and(|a| a.version == version) {
            return Ok(());
        }
        self.keep(&version, text)
            .and_then(|()| self.append(&version, origin))
            .map_err(|e| format!("cannot write to {:?}: {e}", self.directory))
    }

    fn list(&self) -> Result<String, String> {
        let activations = self.activations()?;
        let line = |a: &Activation| {
            let Origin { user, comment } = &a.origin;
            let line = format!("{}  {:.SHORT$}  {user}  {comment}", a.time, a.version);
            format!("{}\n", line.trim_end())
        };
        Ok(activations.iter().map(line).collect())
    }

    pub fn to_json(&self) -> Result<Value, String> {
        let describe = |a: &Activation| {
            json!({
                "time": a.time,
                "version": a.version,
                "user": a.origin.user,
                "comment": a.origin.comment,
            })
        };
        Ok(self.activations()?.iter().map(describe).collect())
    }

    /// The version that begins like this.
    pub fn read(&self, start: &str) -> Result<String, String> {
        let mut versions: Vec<String> =
            self.activations()?.into_iter().map(|a| a.version).collect();
        versions.retain(|version| version.starts_with(start));
        versions.sort();
        versions.dedup();
        let version = match &versions[..] {
            [version] => version,
            [] => return Err(format!("no version {start:?}")),
            _ => return Err(format!("several versions start with {start:?}")),
        };
        let path = self.file(version);
        let text = fs::read_to_string(&path).map_err(|e| format!("cannot read {path:?}: {e}"))?;
        if version_of(&text) != *version {
            return Err(format!("{path:?} has been changed"));
        }
        Ok(text)
    }

    fn activations(&self) -> Result<Vec<Activation>, String> {
        let path = self.activations_file();
        let text = match fs::read_to_string(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
            result => result.map_err(|e| format!("cannot read {path:?}: {e}"))?,
        };
        let parse = |line: &str| {
            let mut parts = line.splitn(4, ' ').map(String::from);
            Some(Activation {
                time: parts.next()?,
                version: parts.next()?,
                origin: Origin {
                    user: parts.next().unwrap_or_default(),
                    comment: parts.next().unwrap_or_default(),
                },
            })
        };
        Ok(text.lines().filter_map(parse).collect())
    }

    fn keep(&self, version: &str, text: &str) -> io::Result<()> {
        private_directories().create(&self.directory)?;
        let path = self.file(version);
        if fs::read_to_string(&path).is_ok_and(|kept| kept == text) {
            return Ok(());
        }
        replace_file(&path, text.as_bytes(), 0o400)
    }

    fn append(&self, version: &str, origin: &Origin) -> io::Result<()> {
        let now = now().map_err(io::Error::other)?;
        let mut file = private_file()
            .append(true)
            .create(true)
            .open(self.activations_file())?;
        let Origin { user, comment } = origin;
        let line = format!("{now} {version} {user} {comment}");
        file.write_all(format!("{}\n", line.trim_end()).as_bytes())?;
        file.sync_all()?;
        // Only Unix can write the change of a directory to disk.
        if cfg!(unix) {
            File::open(&self.directory)?.sync_all()?;
        }
        Ok(())
    }

    fn file(&self, version: &str) -> PathBuf {
        self.directory.join(format!("{version}.toml"))
    }

    fn activations_file(&self) -> PathBuf {
        self.directory.join("activations")
    }
}

/// The SHA-256 hash of a configuration names it.
pub fn version_of(text: &str) -> String {
    let hash = digest(&SHA256, text.as_bytes());
    hash.as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn private_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
}

fn private_directories() -> DirBuilder {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
}
