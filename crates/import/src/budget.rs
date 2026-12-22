//! How much an import reads. Files can include each other many times, and the assistant runs
//! as root, so neither a mistake nor somebody else's file must use up the memory.

use std::{cell::Cell, io::Read, path::Path};

use elisx_config::open_regular;

const LARGEST_FILE: usize = 16 << 20;
/// Of all files together. One that is included twice counts twice.
const LARGEST_TOTAL: usize = 64 << 20;
pub const MOST_FILES: usize = 20_000;
/// Of one line, after variables have been replaced.
pub const LONGEST_LINE: usize = 1 << 20;
/// Names, arguments and lines of one import.
pub const MOST_WORDS: usize = 1_000_000;

pub const TOO_MANY: &str = "there are too many settings";
pub const TOO_LONG: &str = "this line is too long";

#[derive(Default)]
pub struct Budget {
    files: Cell<usize>,
    bytes: Cell<usize>,
}

impl Budget {
    /// Follows links, as web servers do.
    pub fn read(&self, path: &Path) -> Result<String, String> {
        let name = path.display();
        let failed = |e| format!("cannot read {name}: {e}");
        let (file, _) = open_regular(path).map_err(failed)?;
        let mut content = Vec::new();
        // Whatever the size says: files in /proc have none and never end.
        let mut file = file.take(LARGEST_FILE as u64 + 1);
        file.read_to_end(&mut content).map_err(failed)?;
        self.spend(&name.to_string(), content.len())?;
        Ok(String::from_utf8_lossy(&content).into_owned())
    }

    /// Fails if a file of this size is too much.
    pub fn spend(&self, name: &str, size: usize) -> Result<(), String> {
        if size > LARGEST_FILE {
            let most = LARGEST_FILE >> 20;
            return Err(format!("cannot read {name}: it is larger than {most} MiB"));
        }
        self.files.set(self.files.get() + 1);
        self.bytes.set(self.bytes.get() + size);
        if self.files.get() > MOST_FILES || self.bytes.get() > LARGEST_TOTAL {
            return Err(format!(
                "cannot read {name}: all files together are more than {MOST_FILES} or larger \
                 than {} MiB, perhaps they include each other",
                LARGEST_TOTAL >> 20
            ));
        }
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::{
        fs,
        os::unix::fs::symlink,
        process::Command,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering::Relaxed},
            mpsc,
        },
        thread,
        time::Duration,
    };

    use super::Budget;

    /// Somebody exchanges a file and a pipe all the time while it is read.
    #[test]
    fn a_pipe_in_place_of_a_file_stops_nothing() {
        let directory = std::env::temp_dir().join(format!("elisx-swap-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let (file, pipe, place) = (
            directory.join("file"),
            directory.join("pipe"),
            directory.join("place"),
        );
        fs::write(&file, "x").unwrap();
        assert!(
            Command::new("mkfifo")
                .arg(&pipe)
                .status()
                .unwrap()
                .success()
        );
        let stop = Arc::new(AtomicBool::new(false));
        let swapping = {
            let (stop, place, temporary) = (stop.clone(), place.clone(), directory.join("new"));
            thread::spawn(move || {
                for target in [&file, &pipe].into_iter().cycle() {
                    if stop.load(Relaxed) {
                        break;
                    }
                    let _ = fs::remove_file(&temporary);
                    symlink(target, &temporary).unwrap();
                    fs::rename(&temporary, &place).unwrap();
                }
            })
        };
        let (done, finished) = mpsc::channel();
        thread::spawn(move || {
            for _ in 0..5_000 {
                let _ = Budget::default().read(&place);
            }
            let _ = done.send(());
        });
        let result = finished.recv_timeout(Duration::from_secs(30));
        stop.store(true, Relaxed);
        swapping.join().unwrap();
        fs::remove_dir_all(&directory).unwrap();
        assert!(result.is_ok(), "reading waits for a writer of the pipe");
    }
}

/// Counts what variables and includes turn the files into.
#[derive(Default)]
pub struct Meter {
    words: usize,
    text: usize,
}

impl Meter {
    pub fn add(&mut self, words: usize, text: usize) -> Result<(), String> {
        self.words += words;
        self.text += text;
        match self.words > MOST_WORDS || self.text > LARGEST_TOTAL {
            true => Err(TOO_MANY.into()),
            false => Ok(()),
        }
    }
}
