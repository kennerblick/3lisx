use std::{
    error::Error,
    fmt::{self, Display, Formatter},
    io, mem,
    task::{Context, Poll, ready},
};

use http_body_util::BodyExt;
use hyper::body::{Body, Buf, Bytes};
use tokio::{
    io::{AsyncWriteExt, ReadHalf, WriteHalf, split},
    task::JoinSet,
};

use super::{
    Stream,
    record::{Record, Records, body_part, end_of_body},
};
use crate::log::event;

/// More of the messages of a script is not logged.
const LONGEST_MESSAGE: usize = 1024;

pub type Cause = Box<dyn Error + Send + Sync>;

#[derive(Debug)]
pub enum Failure {
    /// The client did not send the body that it announced.
    Upload(Cause),
    Backend(io::Error),
}

impl Display for Failure {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Upload(cause) => write!(f, "upload: {cause}"),
            Self::Backend(error) => write!(f, "backend: {error}"),
        }
    }
}

impl Error for Failure {}

/// A running script. Dropping it closes the connection.
pub struct Exchange {
    records: Records<ReadHalf<Box<dyn Stream>>>,
    /// A task of its own, because a script may answer before it has read everything, and
    /// neither side may wait for the other then.
    upload: JoinSet<Result<(), Cause>>,
    upstream: String,
    messages: Vec<u8>,
}

impl Exchange {
    pub fn start<B>(stream: Box<dyn Stream>, head: Vec<u8>, body: B, upstream: String) -> Self
    where
        B: Body<Data: Send, Error: Into<Cause> + Send> + Send + Unpin + 'static,
    {
        let (input, output) = split(stream);
        let mut tasks = JoinSet::new();
        tasks.spawn(upload(output, head, body));
        Self {
            records: Records::new(input),
            upload: tasks,
            upstream,
            messages: Vec::new(),
        }
    }

    /// The next part of the output, which is never empty. `None` at its end.
    pub fn poll_output(
        &mut self,
        context: &mut Context<'_>,
    ) -> Poll<Result<Option<Bytes>, Failure>> {
        if let Poll::Ready(Some(Ok(Err(cause)))) = self.upload.poll_join_next(context) {
            return Poll::Ready(Err(Failure::Upload(cause)));
        }
        loop {
            match ready!(self.records.poll_next(context)).map_err(Failure::Backend)? {
                Record::Output(data) if data.is_empty() => {}
                Record::Output(data) => return Poll::Ready(Ok(Some(data.into()))),
                Record::Errors(text) => {
                    let space = LONGEST_MESSAGE.saturating_sub(self.messages.len());
                    self.messages.extend(text.into_iter().take(space));
                }
                Record::End => return Poll::Ready(Ok(None)),
            }
        }
    }
}

impl Drop for Exchange {
    fn drop(&mut self) {
        let messages = mem::take(&mut self.messages);
        if !messages.is_empty() {
            let text = String::from_utf8_lossy(&messages);
            event(
                "script message",
                format!("{}: {}", self.upstream, text.trim()),
            );
        }
    }
}

/// Only problems of the body are errors. A script may end without reading everything.
async fn upload<B>(
    mut output: WriteHalf<Box<dyn Stream>>,
    head: Vec<u8>,
    mut body: B,
) -> Result<(), Cause>
where
    B: Body<Error: Into<Cause>> + Unpin,
{
    let mut is_open = output.write_all(&head).await.is_ok();
    while is_open && let Some(frame) = body.frame().await {
        // Trailers have no place in FastCGI.
        if let Ok(mut data) = frame.map_err(Into::into)?.into_data() {
            let data = data.copy_to_bytes(data.remaining());
            is_open = output.write_all(&body_part(&data)).await.is_ok();
        }
    }
    if is_open {
        let _ = output.write_all(&end_of_body()).await;
    }
    Ok(())
}
