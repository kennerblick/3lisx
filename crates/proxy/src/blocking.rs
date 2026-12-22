use hyper::StatusCode;
use tokio::{sync::Semaphore, task::spawn_blocking};

use crate::answer::Refusal;

/// A quarter of the threads that Tokio has for such work. Looking up host names needs some
/// too, and must not wait for a slow disk.
const MOST: u32 = 128;
static PLACES: Semaphore = Semaphore::const_new(MOST as usize);

/// Runs work that waits for the disk in another thread.
pub async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Refusal> {
    let failure = |e: String| Refusal::new(StatusCode::INTERNAL_SERVER_ERROR, e);
    let place = PLACES.acquire().await.map_err(|e| failure(e.to_string()))?;
    // The work goes on if the client leaves, so it takes its place along.
    let done = spawn_blocking(move || {
        let _place = place;
        work()
    });
    done.await.map_err(|e| failure(e.to_string()))
}

#[cfg(test)]
pub async fn all_places() -> tokio::sync::SemaphorePermit<'static> {
    PLACES.acquire_many(MOST).await.unwrap()
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering::SeqCst},
        },
        thread,
        time::Duration,
    };

    use tokio::task::JoinSet;

    use super::*;

    #[tokio::test]
    async fn a_slow_disk_does_not_take_all_threads() {
        let (running, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let mut tasks = JoinSet::new();
        for _ in 0..300 {
            let (running, most) = (running.clone(), most.clone());
            tasks.spawn(async move {
                let work = move || {
                    most.fetch_max(running.fetch_add(1, SeqCst) + 1, SeqCst);
                    thread::sleep(Duration::from_millis(50));
                    running.fetch_sub(1, SeqCst);
                };
                assert!(blocking(work).await.is_ok());
            });
        }
        tasks.join_all().await;
        assert!((2..=128).contains(&most.load(SeqCst)), "{most:?}");
    }
}
