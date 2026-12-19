//! Codes of authenticator apps as described in RFC 6238, with SHA-1, six digits and
//! 30 seconds, because many apps know nothing else.

use aws_lc_rs::{
    constant_time::verify_slices_are_equal,
    hmac::{HMAC_SHA1_FOR_LEGACY_USE_ONLY, Key, sign},
};

use crate::secret::BASE32;

const PERIOD: i64 = 30;
const SECRET_LENGTH: usize = 32;

/// 160 bits that the server and an app share.
pub struct Secret(Key);

impl Secret {
    /// Reads 32 letters and digits in Base32.
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() != SECRET_LENGTH {
            return None;
        }
        let mut bytes = Vec::new();
        for letters in text.as_bytes().chunks(8) {
            let mut bits = 0u64;
            for letter in letters {
                let value = BASE32.iter().position(|known| known == letter)?;
                bits = bits << 5 | value as u64;
            }
            bytes.extend(&bits.to_be_bytes()[3..]);
        }
        Some(Self(Key::new(HMAC_SHA1_FOR_LEGACY_USE_ONLY, &bytes)))
    }

    /// Which period the code belongs to: the current one or a neighbour, because clocks
    /// differ and people need time.
    pub fn period_of(&self, code: &str, now: i64) -> Option<i64> {
        let current = now.div_euclid(PERIOD);
        (current - 1..=current + 1).find(|period| {
            let expected = self.code(*period);
            verify_slices_are_equal(expected.as_bytes(), code.as_bytes()).is_ok()
        })
    }

    #[cfg(test)]
    pub fn code_at(&self, now: i64) -> String {
        self.code(now.div_euclid(PERIOD))
    }

    fn code(&self, period: i64) -> String {
        let tag = sign(&self.0, &period.to_be_bytes());
        let tag = tag.as_ref();
        let start = usize::from(tag[19] & 15);
        let number = tag[start..start + 4]
            .iter()
            .fold(0, |number, byte| number << 8 | u32::from(*byte));
        format!("{:06}", (number & 0x7fff_ffff) % 1_000_000)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::new_shared_secret;

    /// `12345678901234567890`, as in the RFC.
    const SECRET: &str = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";

    #[test]
    fn codes_are_those_of_the_rfc() {
        let secret = Secret::parse(SECRET).unwrap();
        for (time, code) in [
            (59, "287082"),
            (1_111_111_109, "081804"),
            (1_111_111_111, "050471"),
            (1_234_567_890, "005924"),
            (2_000_000_000, "279037"),
            (20_000_000_000, "353130"),
        ] {
            let period = Some(time / PERIOD);
            assert_eq!(secret.code(time / PERIOD), code);
            for now in [time - PERIOD, time, time + PERIOD] {
                assert_eq!(secret.period_of(code, now), period);
            }
            for now in [time - 2 * PERIOD, time + 2 * PERIOD] {
                assert_eq!(secret.period_of(code, now), None);
            }
        }
        for wrong in ["", "87082", "0287082", "28708a"] {
            assert_eq!(secret.period_of(wrong, 59), None);
        }
    }

    #[test]
    fn secrets_have_32_letters() {
        assert!(Secret::parse(&new_shared_secret().unwrap()).is_some());
        for wrong in [
            "",
            &SECRET[1..],
            &SECRET.to_lowercase(),
            &SECRET.replace('G', "1"),
        ] {
            assert!(Secret::parse(wrong).is_none(), "{wrong}");
        }
    }
}
