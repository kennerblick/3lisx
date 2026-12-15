use std::{
    fs, io,
    io::{Read, Seek},
    ops::Range,
    pin::Pin,
    task::{Context, Poll, ready},
};

use hyper::body::{Body, Bytes, Frame, SizeHint};
use tokio::{
    fs::File,
    io::{AsyncRead, ReadBuf},
};

const CHUNK: usize = 64 * 1024;
/// Stays in memory until the client accepts it, so it must not be large.
const SMALL: u64 = 8 * 1024;

/// A part of a file, read while it is sent.
pub struct FileBody {
    /// Already read, but not sent yet. Empty for large parts.
    beginning: Bytes,
    file: File,
    /// Without the beginning.
    remaining: u64,
    buffer: Vec<u8>,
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
            file: File::from_std(file),
            buffer: Vec::new(),
        })
    }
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
        let this = &mut *self;
        let wanted = usize::try_from(this.remaining).map_or(CHUNK, |rest| rest.min(CHUNK));
        this.buffer.resize(wanted, 0);
        let mut target = ReadBuf::new(&mut this.buffer);
        ready!(Pin::new(&mut this.file).poll_read(cx, &mut target))?;
        let length = target.filled().len();
        if length == 0 {
            // The length was already announced, so the client has to notice.
            let error = io::Error::new(io::ErrorKind::UnexpectedEof, "the file became shorter");
            return Poll::Ready(Some(Err(error)));
        }
        let mut chunk = std::mem::take(&mut this.buffer);
        chunk.truncate(length);
        this.remaining -= u64::try_from(length).unwrap_or(this.remaining);
        Poll::Ready(Some(Ok(Frame::data(chunk.into()))))
    }

    fn is_end_stream(&self) -> bool {
        self.beginning.is_empty() && self.remaining == 0
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.beginning.len() as u64 + self.remaining)
    }
}
