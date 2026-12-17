use std::{
    fs::{File, Metadata},
    io::Read,
    path::Path,
};

use hyper::HeaderMap;

use super::{
    conditions::Version,
    failure,
    open::{Found, open},
};
use crate::{
    compression::{self, Coding},
    handler::Refusal,
};

/// A compressed form of a file.
pub struct Variant {
    pub coding: Coding,
    pub version: Version,
    pub content: Content,
}

pub enum Content {
    /// A copy next to the original.
    Stored(File, u64),
    Memory(Vec<u8>),
}

impl Content {
    pub fn size(&self) -> u64 {
        match self {
            Self::Stored(_, size) => *size,
            Self::Memory(data) => data.len() as u64,
        }
    }
}

/// The best form that the client accepts, or `None` for the original.
pub fn find(
    root: &Path,
    headers: &HeaderMap,
    name: &str,
    mut file: &File,
    metadata: &Metadata,
) -> Result<Option<Variant>, Refusal> {
    let codings = compression::accepted(headers);
    for &coding in &codings {
        if let Some(variant) = stored(root, name, metadata, coding) {
            return Ok(Some(variant));
        }
    }
    let size = metadata.len();
    let Some(&coding) = codings.first() else {
        return Ok(None);
    };
    if !(compression::SMALLEST..=compression::LARGEST).contains(&size) {
        return Ok(None);
    }
    let mut data = Vec::new();
    file.read_to_end(&mut data)
        .map_err(|e| failure(format!("{name}: {e}")))?;
    let compressed = coding
        .compress(&data)
        .map_err(|e| failure(format!("{name}: {e}")))?;
    Ok(Some(Variant {
        coding,
        version: Version::of(metadata).variant(coding.name()),
        content: Content::Memory(compressed),
    }))
}

/// A copy such as `a.css.br`. An older copy than the original is ignored, it is probably
/// forgotten.
fn stored(root: &Path, name: &str, original: &Metadata, coding: Coding) -> Option<Variant> {
    let Ok(Found::File(file)) = open(root, &format!("{name}{}", coding.suffix())) else {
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
