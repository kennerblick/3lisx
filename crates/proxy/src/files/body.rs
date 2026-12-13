use std::{
    fs, io,
    io::Seek,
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

/// A part of a file, read while it is sent.
pub struct FileBody {
    file: File,
    remaining: u64,
    buffer: Vec<u8>,
}

impl FileBody {
    pub fn new(mut file: fs::File, part: Range<u64>) -> io::Result<Self> {
        file.seek(io::SeekFrom::Start(part.start))?;
        Ok(Self {
            file: File::from_std(file),
            remaining: part.end - part.start,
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
        self.remaining == 0
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.remaining)
    }
}
