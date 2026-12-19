use std::{
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};

use hyper::body::{Body, Frame, SizeHint};
use tokio::time::{Instant, sleep_until};

/// Remembers when something last made progress. Progress of a request also
/// counts for its connection.
pub struct Activity {
    started: Instant,
    last_millis: AtomicU64,
    parent: Option<Arc<Activity>>,
}

impl Activity {
    pub fn new(parent: Option<Arc<Activity>>) -> Arc<Self> {
        let activity = Self {
            started: Instant::now(),
            last_millis: AtomicU64::new(0),
            parent,
        };
        activity.touch();
        Arc::new(activity)
    }

    pub fn touch(&self) {
        let elapsed = self.started.elapsed().as_millis();
        self.last_millis.store(
            u64::try_from(elapsed).unwrap_or(u64::MAX),
            Ordering::Relaxed,
        );
        if let Some(parent) = &self.parent {
            parent.touch();
        }
    }

    pub fn last(&self) -> Instant {
        self.started + Duration::from_millis(self.last_millis.load(Ordering::Relaxed))
    }

    /// Completes once there has been no progress for `limit`.
    pub async fn stalled(&self, limit: Duration) {
        loop {
            let deadline = self.last() + limit;
            if Instant::now() >= deadline {
                return;
            }
            sleep_until(deadline).await;
        }
    }
}

/// A body that reports every frame as progress.
pub struct ActiveBody<B> {
    body: B,
    activity: Arc<Activity>,
}

impl<B> ActiveBody<B> {
    pub fn new(body: B, activity: Arc<Activity>) -> Self {
        Self { body, activity }
    }
}

impl<B: Body + Unpin> Body for ActiveBody<B> {
    type Data = B::Data;
    type Error = B::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<B::Data>, B::Error>>> {
        let frame = Pin::new(&mut self.body).poll_frame(cx);
        if frame.is_ready() {
            self.activity.touch();
        }
        frame
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMIT: Duration = Duration::from_millis(200);

    #[tokio::test]
    async fn progress_of_a_request_keeps_its_connection_alive() {
        let connection = Activity::new(None);
        let request = Activity::new(Some(connection.clone()));
        let start = Instant::now();

        tokio::time::sleep(LIMIT / 2).await;
        request.touch();
        connection.stalled(LIMIT).await;

        assert!(start.elapsed() >= LIMIT + LIMIT / 2 - Duration::from_millis(5));
    }
}
