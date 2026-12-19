use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering::Relaxed},
        mpsc::{Receiver, Sender, SyncSender, channel, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

use prometheus_client::metrics::counter::Counter;

use super::event;

/// What may wait for a slow disk or a reader that stopped reading.
const QUEUE_BYTES: usize = 16 << 20;
const BATCH_BYTES: usize = 64 << 10;
/// Lines that arrive within this time are written together. Waking the thread for each one
/// costs more than writing it.
const GATHERING: Duration = Duration::from_millis(5);
const PATIENCE_AT_THE_END: Duration = Duration::from_secs(2);
const PAUSE_BETWEEN_REPORTS: Duration = Duration::from_secs(60);

/// Shared by the whole process, like its standard output.
pub static STDOUT: LazyLock<Writer> = LazyLock::new(|| Writer::new(Target::Stdout, QUEUE_BYTES));
static LOST: LazyLock<Counter> = LazyLock::new(Counter::default);

/// Writes lines in a thread of its own. Whoever logs never waits: when too much is
/// waiting already, the line is lost and counted.
#[derive(Clone)]
pub struct Writer {
    queue: Sender<Message>,
    waiting: Arc<AtomicUsize>,
    most: usize,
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
        let (queue, messages) = channel();
        let waiting = Arc::default();
        let thread = Thread {
            messages,
            target,
            waiting: Arc::clone(&waiting),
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
        }
    }

    pub fn write(&self, mut line: Vec<u8>) {
        line.push(b'\n');
        let length = line.len();
        if self.waiting.fetch_add(length, Relaxed) + length > self.most {
            self.waiting.fetch_sub(length, Relaxed);
            lose(1);
        } else if self.queue.send(Message::Line(line)).is_err() {
            lose(1);
        }
    }

    /// After logrotate has renamed the file.
    pub fn reopen(&self) {
        let _ = self.queue.send(Message::Reopen);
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

/// New files can be read by the group, for programs that evaluate them.
fn open(path: &Path) -> io::Result<File> {
    // Opening a pipe could block.
    if path.exists() && !path.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    let mut options = OpenOptions::new();
    options.append(true);
    match options.clone().create_new(true).open(path) {
        Ok(file) => {
            #[cfg(unix)]
            file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o640))?;
            Ok(file)
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => options.open(path),
        Err(e) => Err(e),
    }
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
}
