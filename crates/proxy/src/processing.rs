use std::{
    future::poll_fn,
    pin::{Pin, pin},
    sync::LazyLock,
    task::{Context, Poll, ready},
    thread,
};

use tokio::sync::{AcquireError, Semaphore, SemaphorePermit};

/// Half of the processors. The others are left for everything that needs little time.
static PLACES: LazyLock<Semaphore> = LazyLock::new(|| {
    let processors = thread::available_parallelism().map_or(1, usize::from);
    Semaphore::new(processors.div_ceil(2))
});

/// Never an error, because nobody closes the places.
type Place = Result<SemaphorePermit<'static>, AcquireError>;

/// Lets work that computes for a while wait until a processor may be used for it.
#[derive(Default)]
pub struct Turn {
    waiting: Option<Pin<Box<dyn Future<Output = Place> + Send>>>,
}

impl Turn {
    /// Hold the place only while computing, never while waiting for a client.
    pub fn poll(&mut self, context: &mut Context<'_>) -> Poll<Place> {
        if self.waiting.is_none()
            && let Ok(place) = PLACES.try_acquire()
        {
            return Poll::Ready(Ok(place));
        }
        let waiting = self
            .waiting
            .get_or_insert_with(|| Box::pin(PLACES.acquire()));
        let place = ready!(waiting.as_mut().poll(context));
        self.waiting = None;
        Poll::Ready(place)
    }
}

/// Each step of the work waits for its turn.
pub async fn in_turns<F: Future>(work: F) -> F::Output {
    let mut work = pin!(work);
    let mut turn = Turn::default();
    poll_fn(|context| {
        let _place = ready!(turn.poll(context));
        work.as_mut().poll(context)
    })
    .await
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering::SeqCst},
        },
        time::Duration,
    };

    use tokio::{
        task::JoinSet,
        time::{sleep, timeout},
    };

    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 8)]
    async fn some_processors_stay_free() {
        let places = PLACES.available_permits();
        let running = Arc::new((AtomicUsize::new(0), AtomicUsize::new(0)));
        let mut tasks = JoinSet::new();
        for _ in 0..100 {
            let running = running.clone();
            tasks.spawn(in_turns(async move {
                for _ in 0..3 {
                    let (now, most) = &*running;
                    most.fetch_max(now.fetch_add(1, SeqCst) + 1, SeqCst);
                    thread::sleep(Duration::from_millis(2));
                    now.fetch_sub(1, SeqCst);
                    sleep(Duration::from_millis(1)).await;
                }
            }));
        }
        tasks.join_all().await;
        assert!((1..=places).contains(&running.1.load(SeqCst)));
    }

    #[tokio::test]
    async fn whoever_waits_for_a_client_stops_nobody() {
        let mut silent = JoinSet::new();
        for _ in 0..1000 {
            silent.spawn(in_turns(sleep(Duration::from_secs(60))));
        }
        sleep(Duration::from_millis(50)).await;
        let work = timeout(Duration::from_secs(5), in_turns(async {}));
        assert!(work.await.is_ok());
    }
}
