use std::{
    fs, io,
    io::{Read, Seek},
    ops::Range,
    pin::Pin,
    task::{Context, Poll, ready},
};

use hyper::body::{Body, Bytes, Frame, SizeHint};

use crate::{answer::Refusal, blocking::blocking};

/// Every client that does not read its answer keeps one of these in memory. With half of it,
/// large downloads need about a third more processor time.
const CHUNK: u64 = 64 * 1024;
/// Stays in memory until the client accepts it, so it must not be large.
const SMALL: u64 = 8 * 1024;

/// The file, to go on reading, and what was read.
type Chunk = (fs::File, Vec<u8>);
type Reading = dyn Future<Output = Result<io::Result<Chunk>, Refusal>> + Send;

/// A part of a file, read while it is sent.
pub struct FileBody {
    /// Already read, but not sent yet. Empty for large parts.
    beginning: Bytes,
    /// Without the beginning.
    remaining: u64,
    /// Away while another thread reads.
    file: Option<fs::File>,
    reading: Option<Pin<Box<Reading>>>,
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
            self.reading = Some(Box::pin(blocking(move || read_chunk(file, length))));
        }
        let Some(reading) = &mut self.reading else {
            return Poll::Ready(None);
        };
        let read = ready!(reading.as_mut().poll(cx));
        self.reading = None;
        let (file, chunk) =
            read.map_err(|_| io::Error::other("the thread that reads has failed"))??;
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use http_body_util::BodyExt;
    use tokio::time::timeout;

    use super::*;
    use crate::blocking::all_places;

    #[tokio::test]
    async fn large_files_do_not_take_threads_from_others() {
        let file = fs::File::open("/dev/zero").unwrap();
        let mut body = FileBody::new(file, 0..CHUNK).unwrap();
        let others = all_places().await;
        let short = Duration::from_millis(200);
        assert!(timeout(short, body.frame()).await.is_err());
        drop(others);
        let chunk = body.frame().await.unwrap().unwrap().into_data().unwrap();
        assert_eq!(chunk.len() as u64, CHUNK);
    }
}
