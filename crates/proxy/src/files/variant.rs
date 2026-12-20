use std::{
    fs::{File, Metadata},
    io::{self, Read},
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
    thread,
};

use hyper::body::Bytes;
use tokio::sync::Semaphore;

use super::{
    Question,
    conditions::Version,
    identity::Identity,
    open::{Found, open},
};
use crate::{
    compression::{self, Coding},
    lru::Lru,
};

/// All compressed files together that are kept for the next request.
const LARGEST_TOTAL: usize = 32 << 20;
/// What an entry needs besides its content.
const ENTRY: usize = 512;

/// A compressed form of a file.
pub struct Variant {
    pub coding: Coding,
    pub version: Version,
    pub content: Content,
}

pub enum Content {
    /// A copy next to the original.
    Stored(File, u64),
    /// Compressed when somebody needs it.
    OnDemand,
}

/// The best form that the client accepts, or `None` for the original.
pub fn find(root: &Path, question: &Question, name: &str, metadata: &Metadata) -> Option<Variant> {
    let codings = compression::accepted(&question.headers);
    let stored = codings
        .iter()
        .find_map(|coding| stored(root, question, name, metadata, *coding));
    if stored.is_some() {
        return stored;
    }
    let coding = *codings.first()?;
    let fits = (compression::SMALLEST..=compression::LARGEST).contains(&metadata.len());
    fits.then(|| Variant {
        coding,
        version: Version::of(metadata).variant(coding.name()),
        content: Content::OnDemand,
    })
}

/// A copy such as `a.css.br`. An older copy than the original is ignored, it is probably
/// forgotten.
fn stored(
    root: &Path,
    question: &Question,
    name: &str,
    original: &Metadata,
    coding: Coding,
) -> Option<Variant> {
    let copy = format!("{name}{}", coding.suffix());
    let Ok(Found::File(file)) = open(root, &copy, &question.programs) else {
        return None;
    };
    let metadata = file.metadata().ok()?;
    if metadata.modified().ok()? < original.modified().ok()? {
        return None;
    }
    Some(Variant {
        coding,
        version: Version::of(&metadata).variant(coding.name()),
        content: Content::Stored(file, metadata.len()),
    })
}

/// Compresses files and keeps the results, until the file changes or others need the space.
pub struct Compressor {
    kept: Mutex<Lru<(Identity, Coding), Bytes>>,
    /// Compressing needs a processor for a while, so some are left for everything else.
    places: Semaphore,
}

impl Default for Compressor {
    fn default() -> Self {
        let processors = thread::available_parallelism().map_or(1, usize::from);
        Self {
            kept: Mutex::new(Lru::new(LARGEST_TOTAL)),
            places: Semaphore::new(processors.div_ceil(2)),
        }
    }
}

impl Compressor {
    pub fn kept(&self, metadata: &Metadata, coding: Coding) -> Option<Bytes> {
        let identity = Identity::of(metadata)?;
        self.lock().get(&(identity, coding)).cloned()
    }

    /// `None` if too many files are being compressed, or if the file has just changed.
    pub fn compress(
        &self,
        file: &File,
        metadata: &Metadata,
        coding: Coding,
    ) -> io::Result<Option<Bytes>> {
        if let Some(kept) = self.kept(metadata, coding) {
            return Ok(Some(kept));
        }
        let Ok(_place) = self.places.try_acquire() else {
            return Ok(None);
        };
        let mut data = Vec::new();
        file.take(compression::LARGEST + 1).read_to_end(&mut data)?;
        let compressed = coding.compress(&data)?.into_boxed_slice();
        let compressed = Bytes::from(compressed);
        if data.len() as u64 != metadata.len() {
            return Ok(None);
        }
        if let Some(identity) = Identity::of(metadata)
            && Identity::of(&file.metadata()?).as_ref() == Some(&identity)
        {
            let size = ENTRY + compressed.len();
            self.lock()
                .insert((identity, coding), compressed.clone(), size);
        }
        Ok(Some(compressed))
    }

    #[cfg(test)]
    pub fn all_places(&self) -> Option<tokio::sync::SemaphorePermit<'_>> {
        let all = self.places.available_permits().try_into().ok()?;
        self.places.try_acquire_many(all).ok()
    }

    fn lock(&self) -> MutexGuard<'_, Lru<(Identity, Coding), Bytes>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
