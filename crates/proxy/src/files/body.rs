use std::{
    fs, io,
    io::{Read, Seek},
    ops::Range,
    pin::Pin,
    task::{Context, Poll, ready},
};

use hyper::body::{Body, Bytes, Frame, SizeHint};
use tokio::task::{JoinHandle, spawn_blocking};

/// Every client that does not read its answer keeps one of these in memory. With half of it,
/// large downloads need about a third more processor time.
const CHUNK: u64 = 64 * 1024;
/// Stays in memory until the client accepts it, so it must not be large.
const SMALL: u64 = 8 * 1024;

/// The file, to go on reading, and what was read.
type Chunk = (fs::File, Vec<u8>);

/// A part of a file, read while it is sent.
pub struct FileBody {
    /// Already read, but not sent yet. Empty for large parts.
    beginning: Bytes,
    /// Without the beginning.
    remaining: u64,
    /// Away while another thread reads.
    file: Option<fs::File>,
    reading: Option<JoinHandle<io::Result<Chunk>>>,
}

impl FileBody {
    /// Reads small parts at once. May block.
    pub fn new(mut file: fs::File, part: Range<u64>) -> io::Result<Self> {
        file.seek(io::SeekFrom::Start(part.start))?;
        let size = part.end - part.start;
        let mut beginning = Vec::new();
        if size <= SMALL {
            // One read: `read_to_end` would probe with small reads first.
            beginning.resize(usize::try_from(size).unwrap_or_default(), 0);
            file.read_exact(&mut beginning)?;
        }
        Ok(Self {
            remaining: size - beginning.len() as u64,
            beginning: beginning.into(),
            file: Some(file),
            reading: None,
        })
    }
}

/// The length was already announced, so the client has to notice if the file became shorter.
fn read_chunk(mut file: fs::File, length: u64) -> io::Result<Chunk> {
    let mut chunk = vec![0; usize::try_from(length).unwrap_or_default()];
    file.read_exact(&mut chunk)?;
    Ok((file, chunk))
}

impl Body for FileBody {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<io::Result<Frame<Bytes>>>> {
        if !self.beginning.is_empty() {
            let beginning = std::mem::take(&mut self.beginning);
            return Poll::Ready(Some(Ok(Frame::data(beginning))));
        }
        if self.remaining == 0 {
            return Poll::Ready(None);
        }
        if let Some(file) = self.file.take() {
            let length = self.remaining.min(CHUNK);
            self.reading = Some(spawn_blocking(move || read_chunk(file, length)));
        }
        let Some(reading) = &mut self.reading else {
            return Poll::Ready(None);
        };
        let read = ready!(Pin::new(reading).poll(cx));
        self.reading = None;
        let (file, chunk) = read.map_err(io::Error::other)??;
        self.file = Some(file);
        self.remaining -= chunk.len() as u64;
        Poll::Ready(Some(Ok(Frame::data(chunk.into()))))
    }

    fn is_end_stream(&self) -> bool {
        self.beginning.is_empty() && self.remaining == 0
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.beginning.len() as u64 + self.remaining)
    }
}
