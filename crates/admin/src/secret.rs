use aws_lc_rs::{
    digest::{SHA256, digest},
    rand,
};

/// 32 letters and digits that people do not confuse, so each one carries 5 bits.
const READABLE: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";

/// 256 random bits, for programs.
pub fn new_key() -> Result<String, String> {
    let bytes: [u8; 32] = random()?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// 100 random bits, for people.
pub fn new_password() -> Result<String, String> {
    let bytes: [u8; 20] = random()?;
    let letters = bytes.iter().map(|byte| READABLE[usize::from(byte % 32)]);
    Ok(letters.map(char::from).collect())
}

/// Only for random keys. They are long, so a slow hash would not make them safer.
pub fn hash_key(key: &str) -> Vec<u8> {
    digest(&SHA256, key.as_bytes()).as_ref().into()
}

fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    rand::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}
