use std::{
    pin::Pin,
    sync::{Arc, atomic::Ordering::Relaxed},
    task::{Context, Poll, ready},
};

use hyper::body::{Body, Bytes, Frame, SizeHint};

use super::{
    Cache, Key, LARGEST_ANSWER, LARGEST_RECORDING,
    entry::{Entry, Head},
    size_of_head,
    turns::Turn,
};

/// A body that is passed on unchanged and kept in the cache at its end.
pub struct Recorded<B: Body> {
    body: B,
    recording: Option<Recording>,
}

/// An answer whose body is still arriving.
pub struct Recording {
    head: Head,
    key: Key,
    body: Vec<u8>,
    /// How often the cache had been emptied when the backend was asked.
    cleared: u64,
    reserved: Reserved,
    turn: Option<Turn>,
}

impl Recording {
    /// `None` if too much is being recorded already.
    pub fn new(
        cache: Arc<Cache>,
        head: Head,
        key: Key,
        cleared: u64,
        turn: Option<Turn>,
    ) -> Option<Self> {
        let mut reserved = Reserved { cache, bytes: 0 };
        reserved.grow(size_of_head(&key, &head)).then_some(Self {
            head,
            key,
            body: Vec::new(),
            cleared,
            reserved,
            turn,
        })
    }

    /// `None` if the answer cannot be kept.
    fn add(mut self, data: &[u8]) -> Option<Self> {
        let length = self.body.len() + data.len();
        if length > LARGEST_ANSWER {
            self.give_up();
            return None;
        }
        let capacity = self.body.capacity();
        if length > capacity {
            let larger = length.max(capacity * 2).min(LARGEST_ANSWER);
            if !self.reserved.grow(larger - capacity) {
                return None;
            }
            self.body.reserve_exact(larger - self.body.len());
        }
        self.body.extend_from_slice(data);
        Some(self)
    }

    fn give_up(self) {
        if let Some(turn) = self.turn {
            turn.cannot_be_shared();
        }
    }

    fn finish(self) {
        let entry = Entry {
            head: self.head,
            body: self.body.into_boxed_slice().into(),
        };
        self.reserved.cache.insert(self.key, entry, self.cleared);
    }
}

/// A part of [`LARGEST_RECORDING`], given back when it is dropped.
struct Reserved {
    cache: Arc<Cache>,
    bytes: usize,
}

impl Reserved {
    fn grow(&mut self, by: usize) -> bool {
        let before = self.cache.recording.fetch_add(by, Relaxed);
        self.bytes += by;
        before + by <= LARGEST_RECORDING
    }
}

impl Drop for Reserved {
    fn drop(&mut self) {
        self.cache.recording.fetch_sub(self.bytes, Relaxed);
    }
}

impl<B: Body> Recorded<B> {
    pub fn new(body: B, recording: Option<Recording>) -> Self {
        Self { body, recording }
    }

    fn finish(&mut self) {
        if let Some(recording) = self.recording.take() {
            recording.finish();
        }
    }
}

impl<B: Body<Data = Bytes> + Unpin> Body for Recorded<B> {
    type Data = Bytes;
    type Error = B::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, B::Error>>> {
        let frame = ready!(Pin::new(&mut self.body).poll_frame(context));
        match &frame {
            Some(Ok(frame)) => {
                let recording = self.recording.take();
                self.recording = recording.and_then(|recording| match frame.data_ref() {
                    Some(data) => recording.add(data),
                    None => {
                        // Trailers are not kept.
                        recording.give_up();
                        None
                    }
                });
            }
            Some(Err(_)) => self.recording = None,
            None => self.finish(),
        }
        Poll::Ready(frame)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

/// The server stops asking for frames once the body says it has ended.
impl<B: Body> Drop for Recorded<B> {
    fn drop(&mut self) {
        if self.body.is_end_stream() {
            self.finish();
        }
    }
}

#[cfg(test)]
mod tests {
    use hyper::{Request, Response};

    use super::*;
    use crate::cache::Lookup;

    #[test]
    fn very_long_addresses_are_not_kept() {
        let authority = "example.com".parse().unwrap();
        let lookup = |length: usize| {
            let request = Request::get(format!("/{}", "x".repeat(length)));
            let request = request.body(http_body_util::Empty::<Bytes>::new());
            Lookup::new(&request.unwrap(), 0, "https", &authority).is_some()
        };
        assert!(lookup(7000));
        assert!(!lookup(9000));
    }

    #[test]
    fn long_addresses_count_while_the_answer_arrives() {
        let cache = Arc::new(Cache::default());
        let request = Request::get("/").body(()).unwrap();
        let response = Response::builder().header("cache-control", "max-age=60");
        let response = response.body(()).unwrap();
        let recordings: Vec<_> = (0..5000)
            .filter_map(|_| {
                let head = Head::of(&request, &response)?;
                Recording::new(cache.clone(), head, Key::from([b'x'; 8000]), 0, None)
            })
            .collect();
        let keys = recordings.len() * 2 * 8000;
        assert!(keys > LARGEST_RECORDING / 2, "{keys}");
        assert!(keys <= LARGEST_RECORDING, "{keys}");
    }

    #[test]
    fn answers_that_arrive_have_a_common_limit() {
        let cache = Arc::new(Cache::default());
        let request = Request::get("/").body(()).unwrap();
        let response = Response::builder().header("cache-control", "max-age=60");
        let response = response.body(()).unwrap();
        let mut recordings = Vec::new();
        for number in 0..40 {
            let head = Head::of(&request, &response).unwrap();
            let key = Key::from(format!("{number}").as_bytes());
            let recording = Recording::new(cache.clone(), head, key, 0, None);
            recordings.extend(recording.and_then(|r| r.add(&vec![0; LARGEST_ANSWER])));
        }
        assert_eq!(recordings.len(), 15);
        let reserved = || cache.recording.load(Relaxed);
        assert!(reserved() <= LARGEST_RECORDING);

        let last = recordings.pop().unwrap();
        assert!(last.add(&[0]).is_none(), "larger than allowed");
        recordings.pop().unwrap().finish();
        drop(recordings);
        assert_eq!(reserved(), 0);
        assert!(cache.lock().entries.get(&Key::from(&b"13"[..])).is_some());
    }
}
