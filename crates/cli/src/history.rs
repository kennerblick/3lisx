use std::{
    env,
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use aws_lc_rs::digest::{SHA256, digest};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const DEFAULT_STATE: &str = "/var/lib/3lisx";
const SHORT: usize = 12;

/// Every configuration that has been active. Each one is a file named after its
/// SHA-256 hash, `activations` lists when they became active.
pub struct History {
    directory: PathBuf,
}

struct Activation {
    time: String,
    version: String,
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
    pub fn record(&self, text: &str) -> Result<(), String> {
        let version = hash(text);
        let activations = self.activations()?;
        if activations.last().is_some_and(|a| a.version == version) {
            return Ok(());
        }
        self.keep(&version, text)
            .and_then(|()| self.append(&version))
            .map_err(|e| format!("cannot write to {:?}: {e}", self.directory))
    }

    fn list(&self) -> Result<String, String> {
        let activations = self.activations()?;
        let line = |a: &Activation| format!("{}  {:.SHORT$}\n", a.time, a.version);
        Ok(activations.iter().map(line).collect())
    }

    fn read(&self, start: &str) -> Result<String, String> {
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
        if hash(&text) != *version {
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
            let (time, version) = line.split_once(' ')?;
            Some(Activation {
                time: time.into(),
                version: version.into(),
            })
        };
        Ok(text.lines().filter_map(parse).collect())
    }

    /// A crash never leaves an incomplete version.
    fn keep(&self, version: &str, text: &str) -> io::Result<()> {
        private_directories().create(&self.directory)?;
        let path = self.file(version);
        if fs::read_to_string(&path).is_ok_and(|kept| kept == text) {
            return Ok(());
        }
        let new = path.with_extension("new");
        match fs::remove_file(&new) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut file = private_file(0o400)
            .write(true)
            .create_new(true)
            .open(&new)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(new, path)
    }

    fn append(&self, version: &str) -> io::Result<()> {
        let now = OffsetDateTime::now_utc().replace_nanosecond(0);
        let now = now.map_err(io::Error::other)?;
        let now = now.format(&Rfc3339).map_err(io::Error::other)?;
        let mut file = private_file(0o600)
            .append(true)
            .create(true)
            .open(self.activations_file())?;
        file.write_all(format!("{now} {version}\n").as_bytes())?;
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

fn hash(text: &str) -> String {
    let hash = digest(&SHA256, text.as_bytes());
    hash.as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg_attr(not(unix), allow(unused_variables))]
fn private_file(mode: u32) -> OpenOptions {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
    options
}

fn private_directories() -> DirBuilder {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
}
