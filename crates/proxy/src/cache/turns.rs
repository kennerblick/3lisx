use std::{
    collections::HashMap,
    hash::{BuildHasher, RandomState},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use tokio::sync::Semaphore;

use super::Key;

/// How long requests for an answer that cannot be shared do not wait for each other.
const MEMORY: Duration = Duration::from_secs(10);
const REMEMBERED: usize = 1024;

/// Lets one request for each key ask the backend, while the others wait for its answer.
#[derive(Default)]
pub struct Turns {
    hasher: RandomState,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    running: HashMap<Key, Arc<Semaphore>>,
    /// Keys whose last answer was not for everybody. Each has a fixed place and may push out
    /// another one: then requests wait once more than necessary.
    unshared: HashMap<usize, (u64, Instant)>,
}

pub enum Place {
    First(Turn),
    /// Closed when the first one has finished.
    Behind(Arc<Semaphore>),
    Alone,
}

/// The others stop waiting when this is dropped.
pub struct Turn {
    turns: Arc<Turns>,
    key: Key,
    done: Arc<Semaphore>,
}

impl Turns {
    pub fn enter(self: &Arc<Self>, key: &Key) -> Place {
        let (place, hash) = self.place(key);
        let mut state = self.lock();
        if let Some((known, since)) = state.unshared.get(&place)
            && *known == hash
            && since.elapsed() < MEMORY
        {
            return Place::Alone;
        }
        if let Some(first) = state.running.get(key) {
            return Place::Behind(first.clone());
        }
        let done = Arc::new(Semaphore::new(0));
        state.running.insert(key.clone(), done.clone());
        Place::First(Turn {
            turns: self.clone(),
            key: key.clone(),
            done,
        })
    }

    fn place(&self, key: &Key) -> (usize, u64) {
        let hash = self.hasher.hash_one(key);
        (
            usize::try_from(hash % REMEMBERED as u64).unwrap_or_default(),
            hash,
        )
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Turn {
    /// The next requests for this key would wait in vain.
    pub fn cannot_be_shared(self) {
        let (place, hash) = self.turns.place(&self.key);
        let mut state = self.turns.lock();
        state.unshared.insert(place, (hash, Instant::now()));
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.turns.lock().running.remove(&self.key);
        self.done.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_goes_first_and_nothing_is_left_of_it() {
        let turns = Arc::new(Turns::default());
        let key: Key = b"a"[..].into();
        let Place::First(turn) = turns.enter(&key) else {
            panic!("somebody else is first");
        };
        let Place::Behind(first) = turns.enter(&key) else {
            panic!("two are first");
        };
        assert!(!first.is_closed());
        drop(turn);
        assert!(first.is_closed(), "the others wait in vain");
        assert!(turns.lock().running.is_empty());

        let Place::First(turn) = turns.enter(&key) else {
            panic!("somebody else is first");
        };
        turn.cannot_be_shared();
        assert!(matches!(turns.enter(&key), Place::Alone));
        assert!(matches!(turns.enter(&b"b"[..].into()), Place::First(_)));
        assert!(turns.lock().running.is_empty());
    }
}
