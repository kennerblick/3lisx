use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore},
    time::timeout,
};

use crate::{answer::Refusal, clients::client, limits::Limit};

/// Limits how many requests an upstream gets at a time. Some more wait, but not for long. One
/// client gets at most half of everything, so that it cannot keep others out.
pub struct Slots {
    running: Arc<Semaphore>,
    /// For those that run and those that wait.
    places: Arc<Semaphore>,
    running_of_client: usize,
    places_of_client: usize,
    patience: Duration,
    shares: Mutex<HashMap<IpAddr, Share>>,
}

/// What one client has.
struct Share {
    running: Arc<Semaphore>,
    places: usize,
}

/// The permission to send a request, until it is dropped.
pub struct Slot {
    _running: OwnedSemaphorePermit,
    _running_of_client: OwnedSemaphorePermit,
    _place: OwnedSemaphorePermit,
    _place_of_client: PlaceOfClient,
}

struct PlaceOfClient {
    slots: Arc<Slots>,
    client: IpAddr,
    running: Arc<Semaphore>,
}

impl Slots {
    pub fn new(most_running: usize, most_waiting: usize, patience: Duration) -> Arc<Self> {
        let most_running = most_running.min(Semaphore::MAX_PERMITS);
        let places = most_running
            .saturating_add(most_waiting)
            .min(Semaphore::MAX_PERMITS);
        Arc::new(Self {
            running: Arc::new(Semaphore::new(most_running)),
            places: Arc::new(Semaphore::new(places)),
            running_of_client: most_running.div_ceil(2),
            places_of_client: places.div_ceil(2),
            patience,
            shares: Mutex::default(),
        })
    }

    pub async fn take(self: &Arc<Self>, address: IpAddr) -> Result<Slot, Refusal> {
        let full = || Refusal::busy(Limit::BackendFull, "too many requests wait for the backend");
        let place = self.places.clone().try_acquire_owned();
        let place = place.map_err(|_| full())?;
        let place_of_client = self.place_of_client(client(address)).ok_or_else(full)?;
        let own = place_of_client.running.clone();
        // The own share comes first: whoever waits for it must not block others.
        let permits = async {
            let own = own.acquire_owned().await.ok()?;
            let running = self.running.clone().acquire_owned().await.ok()?;
            Some((own, running))
        };
        let permits = timeout(self.patience, permits).await.ok().flatten();
        let (own, running) = permits.ok_or_else(|| {
            Refusal::busy(
                Limit::BackendWait,
                "the backend had no time for the request",
            )
        })?;
        Ok(Slot {
            _running: running,
            _running_of_client: own,
            _place: place,
            _place_of_client: place_of_client,
        })
    }

    fn place_of_client(self: &Arc<Self>, client: IpAddr) -> Option<PlaceOfClient> {
        let mut shares = self.lock();
        let share = shares.entry(client).or_insert_with(|| Share {
            running: Arc::new(Semaphore::new(self.running_of_client)),
            places: 0,
        });
        if share.places >= self.places_of_client {
            return None;
        }
        share.places += 1;
        Some(PlaceOfClient {
            slots: self.clone(),
            client,
            running: share.running.clone(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<IpAddr, Share>> {
        self.shares.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for PlaceOfClient {
    fn drop(&mut self) {
        let mut shares = self.slots.lock();
        if let Some(share) = shares.get_mut(&self.client) {
            share.places -= 1;
            if share.places == 0 {
                shares.remove(&self.client);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    const GREEDY: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
    const OTHER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));
    const THIRD: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 3));

    #[tokio::test(start_paused = true)]
    async fn one_client_gets_half() {
        let slots = Slots::new(4, 4, Duration::from_secs(10));
        let _first = slots.take(GREEDY).await.ok().unwrap();
        let second = slots.take(GREEDY).await.ok().unwrap();
        let waiting = [(); 2].map(|()| {
            let slots = slots.clone();
            tokio::spawn(async move { slots.take(GREEDY).await.is_ok() })
        });
        tokio::task::yield_now().await;
        assert!(slots.take(GREEDY).await.is_err(), "half of all places");

        let _others = [
            slots.take(OTHER).await.ok().unwrap(),
            slots.take(OTHER).await.ok().unwrap(),
        ];
        assert!(slots.take(THIRD).await.is_err(), "waits too long");
        for waiting in waiting {
            assert!(!waiting.await.unwrap(), "waited as long");
        }
        drop(second);
        assert!(slots.take(GREEDY).await.is_ok());
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_is_kept_about_clients_that_left() {
        let slots = Slots::new(1, 1, Duration::from_secs(10));
        let running = slots.take(GREEDY).await.ok().unwrap();
        let waiting = tokio::spawn({
            let slots = slots.clone();
            async move { slots.take(OTHER).await.is_ok() }
        });
        tokio::task::yield_now().await;
        assert!(slots.take(THIRD).await.is_err(), "no place left");
        waiting.abort();
        assert!(waiting.await.is_err());
        assert!(slots.lock().len() == 1);
        drop(running);
        assert!(slots.lock().is_empty());
        assert!(slots.take(THIRD).await.is_ok());
    }
}
