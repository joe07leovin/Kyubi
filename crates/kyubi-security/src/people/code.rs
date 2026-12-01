//! The reset code: 80 random bits as 16 characters of a base32 alphabet without look-alike
//! letters, written in groups of four. High entropy, so a salted SHA-256 is enough to keep and
//! compare (constant time); nothing slow is needed.

use sha2::{Digest as _, Sha256};
use subtle::ConstantTimeEq as _;
use zeroize::Zeroizing;

/// 32 symbols: A to Z without I and O, and the digits 2 to 9 (no 0, 1).
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const CHARS: usize = 16;
pub const SALT_BYTES: usize = 16;

/// A fresh code, in the printed form `K7QF-2M9X-TR4C-8HJW`.
///
/// # Errors
/// The system has no random source.
pub fn fresh() -> Result<Zeroizing<String>, getrandom::Error> {
    let mut draw = Zeroizing::new([0_u8; CHARS]);
    getrandom::fill(draw.as_mut_slice())?;
    let mut text = Zeroizing::new(String::with_capacity(CHARS + 3));
    for (i, byte) in draw.iter().enumerate() {
        if i > 0 && i % 4 == 0 {
            text.push('-');
        }
        // 256 is a multiple of 32: no bias.
        text.push(ALPHABET[usize::from(byte & 31)] as char);
    }
    Ok(text)
}

/// A typed code without its dashes and spaces, in capitals, when exactly a code's characters
/// (ASCII only); anything else, however long, is refused before any work is done on it.
pub fn normal(typed: &str, longest: usize) -> Option<Zeroizing<String>> {
    if typed.len() > longest {
        return None;
    }
    let mut text = Zeroizing::new(String::with_capacity(CHARS));
    for c in typed.chars() {
        match c {
            ' ' | '-' => {}
            c if c.is_ascii() => text.push(c.to_ascii_uppercase()),
            _ => return None,
        }
    }
    (text.len() == CHARS && text.bytes().all(|b| ALPHABET.contains(&b))).then_some(text)
}

/// The salted hash of a normal code.
pub fn hash(salt: &[u8], code: &str) -> [u8; 32] {
    let mut digest = Sha256::new();
    digest.update(salt);
    digest.update(code.as_bytes());
    digest.finalize().into()
}

/// Whether `code` (normal) is the one `kept` was made from.
pub fn matches(salt: &[u8], kept: &[u8], code: &str) -> bool {
    bool::from(hash(salt, code).as_slice().ct_eq(kept))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_code_is_sixteen_characters_in_four_groups_and_reads_back() {
        let code = fresh().expect("random");
        assert_eq!(code.len(), 19);
        assert_eq!(code.matches('-').count(), 3);
        let normal = normal(&code, 32).expect("normal");
        assert_eq!(normal.len(), 16);
        assert!(!normal.contains(['I', 'O', '0', '1']));
    }

    #[test]
    fn typing_is_forgiving_but_only_in_ascii() {
        let a = normal(" k7qf 2m9x-tr4c 8hjw ", 32).expect("same code");
        assert_eq!(&**a, "K7QF2M9XTR4C8HJW");
        assert!(normal("K7QF-2M9X-TR4C-8HJ\u{ff37}", 64).is_none());
        assert!(normal("K7QF-2M9X-TR4C-8HJ0", 64).is_none());
        assert!(normal(&"K".repeat(33), 32).is_none());
        assert!(normal("\u{0664}\u{0665}\u{0666}\u{0667}", 32).is_none());
    }

    #[test]
    fn a_code_matches_only_itself() {
        let salt = [7_u8; SALT_BYTES];
        let kept = hash(&salt, "K7QF2M9XTR4C8HJW");
        assert!(matches(&salt, &kept, "K7QF2M9XTR4C8HJW"));
        assert!(!matches(&salt, &kept, "K7QF2M9XTR4C8HJX"));
        assert!(!matches(&[8_u8; SALT_BYTES], &kept, "K7QF2M9XTR4C8HJW"));
    }
}
