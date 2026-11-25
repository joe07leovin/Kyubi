//! The one home of hex text for bytes (architecture test): lower-case encoding, and decoding that
//! takes exactly two hex digits per byte (no sign, no space, no odd length).

/// `bytes` as lower-case hex, two digits each.
pub fn encode(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    bytes
        .iter()
        .flat_map(|b| [DIGITS[usize::from(b >> 4)], DIGITS[usize::from(b & 15)]])
        .map(char::from)
        .collect()
}

/// Hex text (either case) as bytes; `None` for an odd length or anything but hex digits.
pub fn decode(text: &str) -> Option<Vec<u8>> {
    decode_with(text, |c| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    })
}

/// Lower-case hex text as bytes (data that is always written lower-case and must be read back
/// exactly so); `None` otherwise.
pub fn decode_lower(text: &str) -> Option<Vec<u8>> {
    decode_with(text, |c| match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    })
}

fn decode_with(text: &str, digit: impl Fn(u8) -> Option<u8>) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    text.as_bytes()
        .chunks(2)
        .map(|pair| Some(digit(pair[0])? << 4 | digit(pair[1])?))
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn every_byte_encodes_as_the_earlier_copies_did_and_decodes_back() {
        let all: Vec<u8> = (0..=u8::MAX).collect();
        let earlier: String = all.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(encode(&all), earlier);
        assert_eq!(decode(&earlier).unwrap(), all);
        assert_eq!(decode_lower(&earlier).unwrap(), all);
        assert_eq!(decode(&earlier.to_uppercase()).unwrap(), all);
        assert_eq!(decode_lower(&earlier.to_uppercase()), None);
    }

    #[test]
    fn anything_but_pairs_of_hex_digits_is_refused() {
        for bad in ["a", "abc", "+f", " f", "0x", "zz", "é0", "f\n"] {
            assert_eq!(decode(bad), None, "{bad:?}");
        }
        assert_eq!(decode(""), Some(vec![]));
    }
}
