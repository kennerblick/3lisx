use std::{
    error::Error,
    mem,
    pin::Pin,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    task::{Context, Poll, ready},
    time::Duration,
};

use hyper::body::{Body, Bytes, Frame, SizeHint};
use tokio::time::{Instant, sleep_until};

use crate::{
    activity::Activity,
    limits::Limit,
    log::Record,
    pace::{Pace, TooSlow},
};

/// Larger parts are divided, so that the speed of a slow client is known soon.
const LARGEST_PART: usize = 16 * 1024;

/// An answer on its way to the client. Its record is complete when it ends.
struct Delivery<B: Body> {
    body: B,
    /// Of a part that was too large.
    rest: Bytes,
    activity: Arc<Activity>,
    record: Record,
    pace: Pace,
}

impl<B: Body> Delivery<B> {
    fn is_complete(&self) -> bool {
        self.rest.is_empty() && self.body.is_end_stream()
    }
}

impl<B: Body<Data = Bytes> + Unpin> Delivery<B> {
    fn poll_part(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, B::Error>>> {
        let mut data = mem::take(&mut self.rest);
        if data.is_empty() {
            match ready!(Pin::new(&mut self.body).poll_frame(cx)).transpose() {
                Ok(Some(frame)) => match frame.into_data() {
                    Ok(new) => data = new,
                    Err(trailers) => return Poll::Ready(Some(Ok(trailers))),
                },
                end => return Poll::Ready(end.transpose()),
            }
        }
        if data.len() > LARGEST_PART {
            self.rest = data.split_off(LARGEST_PART);
        }
        Poll::Ready(Some(Ok(Frame::data(data))))
    }
}

impl<B: Body> Drop for Delivery<B> {
    fn drop(&mut self) {
        self.record.complete |= self.is_complete();
    }
}

/// Empty after the client was too slow. The backend is free again then, although the
/// connection still waits for the client.
type Shared<B> = Mutex<Option<Delivery<B>>>;

fn end_as_too_slow<B: Body>(delivery: &mut Option<Delivery<B>>) {
    if let Some(mut delivery) = delivery.take() {
        delivery.record.limited(Limit::SlowDownload);
        delivery.record.error = Some(TooSlow.to_string());
    }
}

pub struct DeliveredBody<B: Body>(Arc<Shared<B>>);

/// The answers of one connection. A client that accepts nothing at all is only noticed from
/// outside, because nobody asks for the next part of the body then.
pub struct Deliveries<B: Body>(Mutex<Vec<Weak<Shared<B>>>>);

impl<B: Body> Default for Deliveries<B> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<B: Body> Deliveries<B> {
    pub fn start(&self, body: B, activity: Arc<Activity>, record: Record) -> DeliveredBody<B> {
        activity.touch();
        let delivery = Arc::new(Mutex::new(Some(Delivery {
            body,
            rest: Bytes::new(),
            activity,
            pace: Pace::new(record.min_rate),
            record,
        })));
        let mut open = lock(&self.0);
        open.retain(|delivery| delivery.strong_count() > 0);
        open.push(Arc::downgrade(&delivery));
        DeliveredBody(delivery)
    }

    /// Ends answers that the client does not accept. Never completes. New ones are noticed
    /// after `pause` at the latest.
    pub async fn end_slow_ones(&self, pause: Duration) {
        loop {
            let latest = Instant::now() + pause;
            let next = self.end_expired().map_or(latest, |next| next.min(latest));
            sleep_until(next).await;
        }
    }

    /// How long the route of an open answer allows its backend to be silent.
    pub fn patient_until(&self) -> Option<Instant> {
        let open = lock(&self.0);
        let until = open.iter().filter_map(|shared| {
            let shared = shared.upgrade()?;
            let delivery = lock(&shared);
            let delivery = delivery.as_ref()?;
            Some(delivery.activity.last() + delivery.record.idle)
        });
        until.max()
    }

    /// Returns when the next one expires.
    fn end_expired(&self) -> Option<Instant> {
        let open: Vec<Arc<Shared<B>>> = lock(&self.0).iter().filter_map(Weak::upgrade).collect();
        let now = Instant::now();
        let deadlines = open.iter().filter_map(|shared| {
            let mut delivery = lock(shared);
            let deadline = delivery.as_ref()?.pace.deadline()?;
            if deadline > now {
                return Some(deadline);
            }
            end_as_too_slow(&mut delivery);
            None
        });
        deadlines.min()
    }
}

impl<B> Body for DeliveredBody<B>
where
    B: Body<Data = Bytes, Error: Into<Box<dyn Error + Send + Sync>>> + Unpin,
{
    type Data = Bytes;
    type Error = Box<dyn Error + Send + Sync>;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        let mut shared = lock(&self.0);
        let Some(delivery) = shared.as_mut() else {
            return Poll::Ready(Some(Err(TooSlow.into())));
        };
        if delivery.pace.proceed(0).is_err() {
            end_as_too_slow(&mut shared);
            return Poll::Ready(Some(Err(TooSlow.into())));
        }
        let frame = ready!(delivery.poll_part(cx));
        delivery.activity.touch();
        match &frame {
            Some(Ok(frame)) => {
                let bytes = frame.data_ref().map_or(0, Bytes::len);
                delivery.record.bytes += u64::try_from(bytes).unwrap_or(u64::MAX);
                delivery.pace.wait_for_client(bytes);
            }
            Some(Err(_)) => {}
            None => delivery.record.complete = true,
        }
        Poll::Ready(frame.map(|frame| frame.map_err(Into::into)))
    }

    fn is_end_stream(&self) -> bool {
        let delivery = lock(&self.0);
        delivery.as_ref().is_some_and(Delivery::is_complete)
    }

    /// Only asked before the first part.
    fn size_hint(&self) -> SizeHint {
        let delivery = lock(&self.0);
        let size = delivery.as_ref().map(|d| d.body.size_hint());
        size.unwrap_or_default()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use http_body_util::{BodyExt, Full};

    use super::*;
    use crate::log::tests::record;

    #[tokio::test]
    async fn large_parts_are_divided_without_a_change() {
        let content: Vec<u8> = (0..=250).cycle().take(33_768).collect();
        let deliveries = Deliveries::default();
        let body = Full::new(Bytes::from(content.clone()));
        let mut body = deliveries.start(body, Activity::new(None), record(|_| {}));
        let (mut sizes, mut received) = (Vec::new(), Vec::new());
        while !body.is_end_stream() {
            let part = body.frame().await.unwrap().unwrap().into_data().unwrap();
            sizes.push(part.len());
            received.extend(part);
        }
        assert_eq!(sizes, [16_384, 16_384, 1000]);
        assert!(received == content);
    }
}
