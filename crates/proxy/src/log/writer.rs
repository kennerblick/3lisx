use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
        mpsc::{Receiver, Sender, SyncSender, channel, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

use prometheus_client::metrics::counter::Counter;

use super::event;

/// What may wait for a slow disk or a reader that stopped reading.
const QUEUE_BYTES: usize = 16 << 20;
/// Of all logs together.
const ALL_QUEUES_BYTES: usize = 64 << 20;
const BATCH_BYTES: usize = 64 << 10;
/// Lines that arrive within this time are written together. Waking the thread for each one
/// costs more than writing it.
const GATHERING: Duration = Duration::from_millis(5);
const PATIENCE_AT_THE_END: Duration = Duration::from_secs(2);
const PAUSE_BETWEEN_REPORTS: Duration = Duration::from_secs(60);

/// Shared by the whole process, like its standard output.
pub static STDOUT: LazyLock<Writer> = LazyLock::new(|| Writer::new(Target::Stdout, QUEUE_BYTES));
static LOST: LazyLock<Counter> = LazyLock::new(Counter::default);
static ALL_WAITING: AtomicUsize = AtomicUsize::new(0);

/// Writes lines in a thread of its own. Whoever logs never waits: when too much is
/// waiting already, the line is lost and counted.
#[derive(Clone)]
pub struct Writer {
    queue: Sender<Message>,
    waiting: Arc<AtomicUsize>,
    most: usize,
    /// However often logrotate asks, one reopening at a time is enough.
    reopening: Arc<AtomicBool>,
    all: &'static AtomicUsize,
}

enum Message {
    Line(Vec<u8>),
    Reopen,
    Flush(SyncSender<()>),
}

enum Target {
    Stdout,
    File(PathBuf, File),
}

impl Writer {
    pub fn to_file(path: &Path) -> Result<Self, String> {
        let file = open(path).map_err(|e| cannot_open(path, &e))?;
        Ok(Self::new(Target::File(path.into(), file), QUEUE_BYTES))
    }

    fn new(target: Target, most: usize) -> Self {
        Self::sharing(target, most, &ALL_WAITING)
    }

    /// `all` counts what waits in all logs together.
    fn sharing(target: Target, most: usize, all: &'static AtomicUsize) -> Self {
        let (queue, messages) = channel();
        let waiting = Arc::default();
        let reopening = Arc::default();
        let thread = Thread {
            messages,
            target,
            waiting: Arc::clone(&waiting),
            reopening: Arc::clone(&reopening),
            all,
            batch: Vec::new(),
            lines: 0,
        };
        // Without the thread, every line counts as lost.
        let _ = thread::Builder::new()
            .name("log".into())
            .spawn(move || thread.run());
        Self {
            queue,
            waiting,
            most,
            reopening,
            all,
        }
    }

    pub fn write(&self, mut line: Vec<u8>) {
        line.push(b'\n');
        let length = line.len();
        if !reserve(&self.waiting, length, self.most) {
            lose(1);
        } else if !reserve(self.all, length, ALL_QUEUES_BYTES) {
            self.waiting.fetch_sub(length, Relaxed);
            lose(1);
        } else if self.queue.send(Message::Line(line)).is_err() {
            lose(1);
        }
    }

    /// After logrotate has renamed the file.
    pub fn reopen(&self) {
        if !self.reopening.swap(true, Relaxed) {
            let _ = self.queue.send(Message::Reopen);
        }
    }

    /// Waits until everything before is written, but not for long.
    pub fn flush(&self) {
        let (done, written) = sync_channel(1);
        if self.queue.send(Message::Flush(done)).is_ok() {
            let _ = written.recv_timeout(PATIENCE_AT_THE_END);
        }
    }
}

/// Ends when nobody can log any more.
struct Thread {
    messages: Receiver<Message>,
    target: Target,
    waiting: Arc<AtomicUsize>,
    reopening: Arc<AtomicBool>,
    all: &'static AtomicUsize,
    batch: Vec<u8>,
    lines: u64,
}

impl Thread {
    fn run(mut self) {
        while let Ok(message) = self.messages.recv() {
            if matches!(message, Message::Line(_)) {
                thread::sleep(GATHERING);
            }
            self.handle(message);
            while let Ok(message) = self.messages.try_recv() {
                self.handle(message);
            }
            self.write_batch();
        }
    }

    fn handle(&mut self, message: Message) {
        match message {
            Message::Line(line) => {
                self.batch.extend(line);
                self.lines += 1;
                if self.batch.len() >= BATCH_BYTES {
                    self.write_batch();
                }
            }
            Message::Reopen => {
                self.reopening.store(false, Relaxed);
                self.write_batch();
                self.target.reopen();
            }
            Message::Flush(done) => {
                self.write_batch();
                let _ = done.send(());
            }
        }
    }

    /// A full disk or a closed output must not stop the server.
    fn write_batch(&mut self) {
        if self.batch.is_empty() {
            return;
        }
        if self.target.write(&self.batch).is_err() {
            lose(self.lines);
        }
        self.waiting.fetch_sub(self.batch.len(), Relaxed);
        self.all.fetch_sub(self.batch.len(), Relaxed);
        self.batch.clear();
        self.lines = 0;
    }
}

impl Target {
    fn write(&mut self, lines: &[u8]) -> io::Result<()> {
        match self {
            Self::Stdout => io::stdout().lock().write_all(lines),
            Self::File(_, file) => file.write_all(lines),
        }
    }

    fn reopen(&mut self) {
        if let Self::File(path, file) = self {
            match open(path) {
                Ok(new) => *file = new,
                Err(e) => event("log file still the old one", cannot_open(path, &e)),
            }
        }
    }
}

/// Whether `length` more bytes stay within `most`.
fn reserve(waiting: &AtomicUsize, length: usize, most: usize) -> bool {
    if waiting.fetch_add(length, Relaxed) + length > most {
        waiting.fetch_sub(length, Relaxed);
        return false;
    }
    true
}

pub fn lost_lines() -> Counter {
    LOST.clone()
}

/// Reports it once a minute at most. The report itself can be lost, too.
fn lose(lines: u64) {
    static LAST_REPORT: Mutex<Option<Instant>> = Mutex::new(None);
    LOST.inc_by(lines);
    let mut last = LAST_REPORT.lock().unwrap_or_else(PoisonError::into_inner);
    if last.is_some_and(|last| last.elapsed() < PAUSE_BETWEEN_REPORTS) {
        return;
    }
    *last = Some(Instant::now());
    drop(last);
    event("log lines lost", format!("{} since the start", LOST.get()));
}

fn cannot_open(path: &Path, error: &io::Error) -> String {
    format!("cannot open the log {}: {error}", path.display())
}

/// The system only says that there are too many links.
fn named_link(error: io::Error) -> io::Error {
    #[cfg(unix)]
    if error.raw_os_error() == Some(rustix::io::Errno::LOOP.raw_os_error()) {
        return io::Error::other("it is a link");
    }
    error
}

/// Files can be read by the group, for programs that evaluate them, but by nobody else.
fn open(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Neither a link to another file nor a pipe that waits for a reader.
        let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
        options.custom_flags(flags.bits().cast_signed());
    }
    let (file, is_new) = match options.clone().create_new(true).open(path) {
        Ok(file) => (file, true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            (options.open(path).map_err(named_link)?, false)
        }
        Err(e) => return Err(e),
    };
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if meta.uid() != rustix::process::geteuid().as_raw() {
            return Err(io::Error::other("it belongs to another user"));
        }
        let rights = meta.mode() & 0o777;
        let wanted = if is_new { 0o640 } else { rights & 0o640 };
        if wanted != rights {
            file.set_permissions(PermissionsExt::from_mode(wanted))?;
        }
    }
    Ok(file)
}

#[cfg(unix)]
#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};

    use super::*;

    fn directory(name: &str) -> PathBuf {
        let name = format!("elisx-writer-{name}-{}", std::process::id());
        let directory = std::env::temp_dir().join(name);
        fs::create_dir(&directory).unwrap();
        directory
    }

    /// Nobody reads from the pipe, so writing to it blocks.
    #[test]
    fn blocked_output_loses_lines_but_stops_nobody() {
        let directory = directory("blocked");
        let pipe = directory.join("pipe");
        let made = Command::new("mkfifo").arg(&pipe).status().unwrap();
        assert!(made.success());
        let reader = OpenOptions::new().read(true).write(true).open(&pipe);
        let reader = reader.unwrap();
        let file = OpenOptions::new().write(true).open(&pipe).unwrap();
        let writer = Writer::new(Target::File(pipe, file), 1 << 20);

        let lost = LOST.get();
        let start = Instant::now();
        for _ in 0..10_000 {
            writer.write(vec![b'x'; 999]);
        }
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(LOST.get() - lost >= 8000, "{}", LOST.get() - lost);
        assert!(writer.waiting.load(Relaxed) <= 1 << 20);
        drop(reader);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn renamed_file_is_replaced_by_a_new_one() {
        let directory = directory("renamed");
        let (file, old) = (directory.join("a.log"), directory.join("a.log.1"));
        let writer = Writer::to_file(&file).unwrap();
        writer.write(b"1".into());
        writer.flush();
        fs::rename(&file, &old).unwrap();
        writer.write(b"2".into());
        writer.reopen();
        writer.write(b"3".into());
        writer.flush();

        assert_eq!(fs::read_to_string(&old).unwrap(), "1\n2\n");
        assert_eq!(fs::read_to_string(&file).unwrap(), "3\n");
        let mode = fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
        assert!(Writer::to_file(&directory).is_err());
        fs::remove_dir_all(directory).unwrap();
    }

    /// Whoever may write to the directory could otherwise read the log or let 3lisx write elsewhere.
    #[test]
    fn logs_are_neither_links_nor_pipes_nor_readable_by_all() {
        let directory = directory("foreign");
        let (log, other, pipe) = (
            directory.join("a.log"),
            directory.join("other"),
            directory.join("pipe"),
        );
        fs::write(&other, "").unwrap();
        std::os::unix::fs::symlink(&other, &log).unwrap();
        assert!(Writer::to_file(&log).is_err());
        assert!(
            Command::new("mkfifo")
                .arg(&pipe)
                .status()
                .unwrap()
                .success()
        );
        let start = Instant::now();
        assert!(Writer::to_file(&pipe).is_err());
        assert!(start.elapsed() < Duration::from_secs(1));

        fs::set_permissions(&other, fs::Permissions::from_mode(0o666)).unwrap();
        assert!(Writer::to_file(&other).is_ok());
        let mode = fs::metadata(&other).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn many_slow_logs_share_one_limit() {
        let directory = directory("many");
        // Not the one of the process, which other tests need.
        let all = Box::leak(Box::new(AtomicUsize::new(0)));
        let mut readers = Vec::new();
        let writers: Vec<Writer> = (0..6)
            .map(|i| {
                let pipe = directory.join(i.to_string());
                assert!(
                    Command::new("mkfifo")
                        .arg(&pipe)
                        .status()
                        .unwrap()
                        .success()
                );
                readers.push(
                    OpenOptions::new()
                        .read(true)
                        .write(true)
                        .open(&pipe)
                        .unwrap(),
                );
                let file = OpenOptions::new().write(true).open(&pipe).unwrap();
                Writer::sharing(Target::File(pipe, file), QUEUE_BYTES, all)
            })
            .collect();
        for writer in &writers {
            for _ in 0..(QUEUE_BYTES >> 16) {
                writer.write(vec![b'x'; 1 << 16]);
            }
        }
        let waiting: usize = writers.iter().map(|w| w.waiting.load(Relaxed)).sum();
        assert!(waiting <= ALL_QUEUES_BYTES, "{}", waiting >> 20);
        assert!(all.load(Relaxed) <= ALL_QUEUES_BYTES);
        drop(readers);
        fs::remove_dir_all(directory).unwrap();
    }
}
