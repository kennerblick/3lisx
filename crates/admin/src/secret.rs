use aws_lc_rs::{
    digest::{SHA256, digest},
    rand,
};

/// The alphabet of RFC 4648.
pub const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
/// 32 letters and digits that people do not confuse, so each one carries 5 bits.
const READABLE: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";

/// 256 random bits, for programs.
pub fn new_key() -> Result<String, String> {
    let bytes: [u8; 32] = random()?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// 100 random bits, for people.
pub fn new_password() -> Result<String, String> {
    letters::<20>(READABLE)
}

/// 160 random bits, for an authenticator app.
pub fn new_shared_secret() -> Result<String, String> {
    letters::<32>(BASE32)
}

/// Only for random keys. They are long, so a slow hash would not make them safer.
pub fn hash_key(key: &str) -> Vec<u8> {
    digest(&SHA256, key.as_bytes()).as_ref().into()
}

fn letters<const N: usize>(alphabet: &[u8; 32]) -> Result<String, String> {
    let bytes: [u8; N] = random()?;
    let letters = bytes.iter().map(|byte| alphabet[usize::from(byte % 32)]);
    Ok(letters.map(char::from).collect())
}

fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    rand::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}
