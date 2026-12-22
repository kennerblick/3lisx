use std::{
    error::Error,
    io::{self, Write},
    mem,
    pin::Pin,
    task::{Context, Poll, ready},
    time::Duration,
};

use flate2::{Compression, write::GzEncoder};
use hyper::body::{Body, Bytes, Frame};
use tokio::time::{Instant, Sleep, sleep};

use super::{AnswerBody, Coding};
use crate::processing::Turn;

/// Each flush costs time and makes the result larger, so a backend that sends single bytes
/// must not cause one for each of them.
const BETWEEN_FLUSHES: Duration = Duration::from_millis(100);

/// The answer of a backend, compressed while it arrives.
pub struct CompressedBody {
    inner: AnswerBody,
    encoder: Option<Encoder>,
    /// Trailers wait until the end of the compressed data has been sent.
    trailers: Option<Frame<Bytes>>,
    turn: Turn,
    /// Whether the encoder keeps something back.
    is_waiting: bool,
    /// Over when the next flush is allowed.
    pause: Pin<Box<Sleep>>,
}

impl CompressedBody {
    pub fn new(inner: AnswerBody, coding: Coding) -> Self {
        Self {
            inner,
            encoder: Some(Encoder::new(coding)),
            trailers: None,
            turn: Turn::default(),
            is_waiting: false,
            pause: Box::pin(sleep(Duration::ZERO)),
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
            let _place = ready!(this.turn.poll(context));
            let frame = match Pin::new(&mut this.inner).poll_frame(context) {
                Poll::Ready(Some(Ok(frame))) => frame,
                Poll::Ready(Some(Err(error))) => return Poll::Ready(Some(Err(error))),
                Poll::Ready(None) => return Poll::Ready(this.finish().map(data)),
                // A page that is built while it is sent reaches the client without waiting.
                Poll::Pending if this.is_waiting => {
                    ready!(this.pause.as_mut().poll(context));
                    this.pause.as_mut().reset(Instant::now() + BETWEEN_FLUSHES);
                    this.is_waiting = false;
                    return Poll::Ready(Some(data(encoder.flush())));
                }
                Poll::Pending => return Poll::Pending,
            };
            match frame.into_data() {
                Ok(input) => {
                    this.is_waiting |= !input.is_empty();
                    match encoder.write(&input) {
                        Ok(output) if output.is_empty() => {}
                        output => return Poll::Ready(Some(data(output))),
                    }
                }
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

    /// What is ready so far, often nothing.
    pub fn write(&mut self, input: &[u8]) -> io::Result<Bytes> {
        let output = match self {
            Self::Brotli(writer) => {
                writer.write_all(input)?;
                writer.get_mut()
            }
            Self::Gzip(writer) => {
                writer.write_all(input)?;
                writer.get_mut()
            }
        };
        Ok(mem::take(output).into())
    }

    /// The rest of what was written.
    fn flush(&mut self) -> io::Result<Bytes> {
        let output = match self {
            Self::Brotli(writer) => {
                writer.flush()?;
                writer.get_mut()
            }
            Self::Gzip(writer) => {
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
