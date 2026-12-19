use std::{
    error::Error,
    pin::Pin,
    task::{Context, Poll},
};

use http_body_util::Limited;
use hyper::body::{Body, Buf, Frame, Incoming, SizeHint};
use tokio::time::{Sleep, sleep_until};

use crate::pace::{MinRate, Pace, TooSlow};

type Cause = Box<dyn Error + Send + Sync>;

/// The body of a request, on its way to a backend.
pub type Upload = Limited<PacedBody<Incoming>>;

/// Ends with an error if the body is too large, because not every client announces the size,
/// or if the client is too slow.
pub fn upload(body: Incoming, most: u64, rate: MinRate) -> Upload {
    let most = usize::try_from(most).unwrap_or(usize::MAX);
    Limited::new(PacedBody::new(body, rate), most)
}

pub struct PacedBody<B> {
    body: B,
    pace: Pace,
    /// Wakes the request up when the client has waited too long.
    alarm: Option<Pin<Box<Sleep>>>,
}

impl<B> PacedBody<B> {
    fn new(body: B, rate: MinRate) -> Self {
        Self {
            body,
            pace: Pace::new(rate),
            alarm: None,
        }
    }

    fn poll_alarm(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        let Some(deadline) = self.pace.deadline() else {
            return Poll::Pending;
        };
        let alarm = self
            .alarm
            .get_or_insert_with(|| Box::pin(sleep_until(deadline)));
        if alarm.deadline() != deadline {
            alarm.as_mut().reset(deadline);
        }
        alarm.as_mut().poll(cx)
    }
}

impl<B: Body<Error: Into<Cause>> + Unpin> Body for PacedBody<B> {
    type Data = B::Data;
    type Error = Cause;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<B::Data>, Cause>>> {
        let Poll::Ready(frame) = Pin::new(&mut self.body).poll_frame(cx) else {
            self.pace.wait_for_client(0);
            return self.poll_alarm(cx).map(|()| Some(Err(TooSlow.into())));
        };
        Poll::Ready(frame.map(|frame| {
            let frame = frame.map_err(Into::into)?;
            let bytes = frame.data_ref().map_or(0, Buf::remaining);
            self.pace.proceed(bytes)?;
            Ok(frame)
        }))
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}
