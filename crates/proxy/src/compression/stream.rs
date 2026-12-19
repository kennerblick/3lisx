use std::{
    error::Error,
    io::{self, Write},
    mem,
    pin::Pin,
    task::{Context, Poll, ready},
};

use flate2::{Compression, write::GzEncoder};
use hyper::body::{Body, Bytes, Frame};

use super::{AnswerBody, Coding};

/// The answer of a backend, compressed while it arrives.
pub struct CompressedBody {
    inner: AnswerBody,
    encoder: Option<Encoder>,
    /// Trailers wait until the end of the compressed data has been sent.
    trailers: Option<Frame<Bytes>>,
}

impl CompressedBody {
    pub fn new(inner: AnswerBody, coding: Coding) -> Self {
        Self {
            inner,
            encoder: Some(Encoder::new(coding)),
            trailers: None,
        }
    }

    fn finish(&mut self) -> Option<io::Result<Bytes>> {
        self.encoder.take().map(Encoder::finish)
    }
}

impl Body for CompressedBody {
    type Data = Bytes;
    type Error = Box<dyn Error + Send + Sync>;

    fn poll_frame(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        let this = self.get_mut();
        loop {
            let Some(encoder) = &mut this.encoder else {
                return Poll::Ready(this.trailers.take().map(Ok));
            };
            let frame = match ready!(Pin::new(&mut this.inner).poll_frame(context)) {
                Some(Ok(frame)) => frame,
                Some(Err(error)) => return Poll::Ready(Some(Err(error))),
                None => return Poll::Ready(this.finish().map(data)),
            };
            match frame.into_data() {
                Ok(input) => match encoder.write(&input) {
                    Ok(output) if output.is_empty() => {}
                    output => return Poll::Ready(Some(data(output))),
                },
                Err(trailers) => {
                    this.trailers = Some(trailers);
                    return Poll::Ready(this.finish().map(data));
                }
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        self.encoder.is_none() && self.trailers.is_none()
    }
}

fn data(output: io::Result<Bytes>) -> Result<Frame<Bytes>, Box<dyn Error + Send + Sync>> {
    Ok(Frame::data(output?))
}

pub enum Encoder {
    Brotli(Box<brotli::CompressorWriter<Vec<u8>>>),
    Gzip(GzEncoder<Vec<u8>>),
}

impl Encoder {
    pub fn new(coding: Coding) -> Self {
        match coding {
            // Quality 5 of 11: most of the gain, little of the time.
            Coding::Brotli => Self::Brotli(Box::new(brotli::CompressorWriter::new(
                Vec::new(),
                4096,
                5,
                22,
            ))),
            Coding::Gzip => Self::Gzip(GzEncoder::new(Vec::new(), Compression::default())),
        }
    }

    /// What is compressed so far. Each part is flushed, so that answers which arrive slowly,
    /// such as a page that is built while it is sent, reach the client without waiting.
    pub fn write(&mut self, input: &[u8]) -> io::Result<Bytes> {
        let output = match self {
            Self::Brotli(writer) => {
                writer.write_all(input)?;
                writer.flush()?;
                writer.get_mut()
            }
            Self::Gzip(writer) => {
                writer.write_all(input)?;
                writer.flush()?;
                writer.get_mut()
            }
        };
        Ok(mem::take(output).into())
    }

    pub fn finish(self) -> io::Result<Bytes> {
        let output = match self {
            Self::Brotli(writer) => writer.into_inner(),
            Self::Gzip(writer) => writer.finish()?,
        };
        Ok(output.into())
    }
}
