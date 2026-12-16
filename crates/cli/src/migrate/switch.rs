//! Switches from the old web server to 3lisx and back. Records the state of both units
//! before it changes anything, so that the way back restores exactly that state.

use std::{fs, path::Path, process::Command};

const OURS: &str = "3lisx.service";
const RECORD: &str = "/var/lib/3lisx/migration";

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

    fn parse(line: &str) -> Option<Self> {
        let mut words = line.split_whitespace();
        Some(Self {
            name: words.next()?.into(),
            enabled: words.next()? == "enabled",
            running: words.next()? == "running",
        })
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
    pub fn recorded() -> Option<Self> {
        parse(&fs::read_to_string(RECORD).ok()?)
    }

    pub fn record(&self) -> Result<(), String> {
        let folder = Path::new(RECORD)
            .parent()
            .ok_or("no folder for the record")?;
        let text = format!("{}\n{}\n", self.old.line(), self.ours.line());
        fs::create_dir_all(folder)
            .and_then(|()| fs::write(RECORD, text))
            .map_err(|e| format!("cannot write {RECORD}: {e}"))
    }

    pub fn switch(&self) -> Result<(), String> {
        systemctl(&["disable", "--quiet", "--now", &self.old.name])?;
        systemctl(&["enable", "--quiet", "--now", OURS])
    }

    /// 3lisx first, so that the old server finds its ports free.
    pub fn back(&self) -> Result<(), String> {
        self.ours.restore()?;
        self.old.restore()?;
        fs::remove_file(RECORD).map_err(|e| format!("cannot remove {RECORD}: {e}"))
    }
}

fn parse(text: &str) -> Option<Before> {
    let mut units = text.lines().filter_map(Unit::parse);
    Some(Before {
        old: units.next()?,
        ours: units.next()?,
    })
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

    #[test]
    fn the_record_is_read_back() {
        let before = Before {
            old: Unit {
                name: "nginx.service".into(),
                enabled: true,
                running: true,
            },
            ours: Unit {
                name: OURS.into(),
                enabled: false,
                running: false,
            },
        };
        let text = format!("{}\n{}\n", before.old.line(), before.ours.line());
        assert_eq!(
            text,
            "nginx.service enabled running\n3lisx.service disabled stopped\n"
        );
        assert_eq!(parse(&text), Some(before));
        assert_eq!(parse("nginx.service enabled\n"), None);
    }
}
