//! Switches from the old web server to 3lisx and back. Records the state of both units
//! before it changes anything, so that the way back restores exactly that state.

use std::{
    fs::{self, DirBuilder},
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Command,
};

use elisx_config::{check_directory, read_private, replace_file};

use super::detect::Kind;

const OURS: &str = "3lisx.service";
/// Only for root. The service must not decide which units root starts (ADR-0054).
const FOLDER: &str = "/var/lib/3lisx-migrate";

/// The state of a systemd unit.
#[derive(Debug, PartialEq, Eq)]
pub struct Unit {
    pub name: String,
    pub enabled: bool,
    pub running: bool,
}

impl Unit {
    fn now(name: &str) -> Self {
        Self {
            name: name.into(),
            enabled: systemctl(&["is-enabled", "--quiet", name]).is_ok(),
            running: systemctl(&["is-active", "--quiet", name]).is_ok(),
        }
    }

    fn line(&self) -> String {
        let enabled = if self.enabled { "enabled" } else { "disabled" };
        let running = if self.running { "running" } else { "stopped" };
        format!("{} {enabled} {running}", self.name)
    }

    /// Only what `line` writes.
    fn parse(line: &str) -> Option<Self> {
        let words: Vec<&str> = line.split(' ').collect();
        let [name, enabled, running] = words[..] else {
            return None;
        };
        let unit = Self {
            name: name.into(),
            enabled: enabled == "enabled",
            running: running == "running",
        };
        (unit.line() == line).then_some(unit)
    }

    fn restore(&self) -> Result<(), String> {
        let enable = if self.enabled { "enable" } else { "disable" };
        let start = if self.running { "start" } else { "stop" };
        systemctl(&[enable, "--quiet", &self.name])?;
        systemctl(&[start, &self.name])
    }
}

/// The old server and 3lisx as they were before the switch.
#[derive(Debug, PartialEq, Eq)]
pub struct Before {
    pub old: Unit,
    pub ours: Unit,
}

impl Before {
    pub fn now(old: &str) -> Self {
        Self {
            old: Unit::now(old),
            ours: Unit::now(OURS),
        }
    }

    /// `None` if there was no switch, or it was undone.
    pub fn recorded() -> Result<Option<Self>, String> {
        read(Path::new(FOLDER))
    }

    pub fn record(&self) -> Result<(), String> {
        write(Path::new(FOLDER), self)
    }

    pub fn switch(&self) -> Result<(), String> {
        systemctl(&["disable", "--quiet", "--now", &self.old.name])?;
        systemctl(&["enable", "--quiet", "--now", OURS])
    }

    /// 3lisx first, so that the old server finds its ports free.
    pub fn back(&self) -> Result<(), String> {
        self.ours.restore()?;
        self.old.restore()?;
        let record = record_in(Path::new(FOLDER));
        fs::remove_file(&record).map_err(|e| format!("cannot remove {record:?}: {e}"))
    }

    fn text(&self) -> String {
        format!("{}\n{}\n", self.old.line(), self.ours.line())
    }
}

fn record_in(folder: &Path) -> PathBuf {
    folder.join("record")
}

fn read(folder: &Path) -> Result<Option<Before>, String> {
    if matches!(fs::symlink_metadata(folder), Err(e) if e.kind() == ErrorKind::NotFound) {
        return Ok(None);
    }
    check_directory(folder, 0o077)?;
    let record = record_in(folder);
    let content = match read_private(&record) {
        Ok(content) => content,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot use {record:?}: {e}")),
    };
    let before = std::str::from_utf8(&content).ok().and_then(parse);
    before.map(Some).ok_or_else(|| {
        format!("{record:?} was not written by this program. Switch by hand, then remove it.")
    })
}

fn write(folder: &Path, before: &Before) -> Result<(), String> {
    let text = before.text();
    // Otherwise there would be no way back.
    if parse(&text).is_none() {
        return Err(format!("cannot switch back to {} later", before.old.name));
    }
    let mut private = DirBuilder::new();
    private.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut private, 0o700);
    private
        .create(folder)
        .map_err(|e| format!("cannot create {folder:?}: {e}"))?;
    check_directory(folder, 0o077)?;
    let record = record_in(folder);
    replace_file(&record, text.as_bytes(), 0o600)
        .map_err(|e| format!("cannot write {record:?}: {e}"))
}

/// `systemctl` runs as root and also takes paths of units, so only known names count.
fn parse(text: &str) -> Option<Before> {
    let lines: Vec<&str> = text.lines().collect();
    let [old, ours] = lines[..] else {
        return None;
    };
    let before = Before {
        old: Unit::parse(old)?,
        ours: Unit::parse(ours)?,
    };
    (Kind::has_unit(&before.old.name) && before.ours.name == OURS).then_some(before)
}

fn systemctl(arguments: &[&str]) -> Result<(), String> {
    let status = Command::new("systemctl").args(arguments).status();
    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(_) => Err(format!("systemctl {} failed", arguments.join(" "))),
        Err(e) => Err(format!("cannot run systemctl: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECORD: &str = "nginx.service enabled running\n3lisx.service disabled stopped\n";

    #[test]
    fn forged_records_name_no_units() {
        assert_eq!(parse(RECORD).unwrap().text(), RECORD);
        for (from, to) in [
            ("nginx.service", "ssh.service"),
            ("nginx.service", "/var/lib/3lisx/evil.service"),
            ("nginx.service", "--root=/tmp"),
            ("3lisx.service", "/var/lib/3lisx/evil.service"),
            ("3lisx.service", "ssh.service"),
            ("enabled", "Enabled"),
            ("running", "running ssh.service"),
            ("nginx.service ", " nginx.service  "),
            ("stopped\n", "stopped\nssh.service enabled running\n"),
            ("3lisx.service disabled stopped\n", ""),
        ] {
            let forged = RECORD.replace(from, to);
            assert_ne!(forged, RECORD);
            assert_eq!(parse(&forged), None, "{forged}");
        }
    }

    #[cfg(unix)]
    mod files {
        use std::{
            fs::Permissions,
            os::unix::fs::{PermissionsExt, symlink},
        };

        use super::*;

        struct Place(PathBuf);

        impl Place {
            fn new(name: &str) -> Self {
                let name = format!("elisx-record-{name}-{}", std::process::id());
                let place = Self(std::env::temp_dir().join(name));
                fs::create_dir(&place.0).unwrap();
                place
            }

            fn folder(&self) -> PathBuf {
                self.0.join("folder")
            }
        }

        impl Drop for Place {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        fn allow(path: &Path, mode: u32) {
            fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
        }

        #[test]
        fn only_private_records_are_read() {
            let place = Place::new("read");
            let folder = place.folder();
            assert_eq!(read(&folder), Ok(None));
            let before = parse(RECORD).unwrap();
            write(&folder, &before).unwrap();
            assert_eq!(read(&folder), Ok(Some(before)));

            let record = record_in(&folder);
            allow(&record, 0o620);
            assert!(read(&folder).is_err(), "others can write to the record");
            allow(&record, 0o600);
            allow(&folder, 0o770);
            assert!(read(&folder).is_err(), "others can replace the record");
            allow(&folder, 0o700);
            assert!(read(&folder).unwrap().is_some());

            let elsewhere = place.0.join("elsewhere");
            fs::rename(&record, &elsewhere).unwrap();
            symlink(&elsewhere, &record).unwrap();
            assert!(read(&folder).is_err(), "the record is a link");
            fs::remove_file(&record).unwrap();
            assert_eq!(read(&folder), Ok(None));
        }

        #[test]
        fn links_are_not_written_through() {
            let place = Place::new("write");
            let folder = place.folder();
            let victim = place.0.join("victim");
            fs::write(&victim, "untouched").unwrap();
            fs::create_dir(&folder).unwrap();
            allow(&folder, 0o700);
            symlink(&victim, record_in(&folder)).unwrap();
            write(&folder, &parse(RECORD).unwrap()).unwrap();
            assert_eq!(fs::read_to_string(&victim).unwrap(), "untouched");
            assert!(read(&folder).unwrap().is_some());
        }

        #[test]
        fn nothing_is_recorded_that_cannot_be_undone() {
            let place = Place::new("unknown");
            let mut before = parse(RECORD).unwrap();
            before.old.name = "other.service".into();
            assert!(write(&place.folder(), &before).is_err());
            assert!(!place.folder().exists());
        }
    }
}
