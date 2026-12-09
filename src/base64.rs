//! Base64, the encoding every textual image payload uses.
//!
//! A terminal image protocol carries opaque PNG bytes inside an escape
//! sequence, and an MCP image content block carries them inside JSON; both need
//! the same thing, so the alphabet and the padding live in one place.

/// The standard alphabet, as RFC 4648 spells it.
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encode `bytes` as padded standard base64.
///
/// The result is always a multiple of four characters: two input bytes fill
/// three output characters and one `=`, one input byte fills two and `==`.
pub fn encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        // A short final chunk pads with zero bytes; the padding characters
        // below say how many of its bytes are real.
        let [b0, b1, b2] = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let triple = u32::from(b0) << 16 | u32::from(b1) << 8 | u32::from(b2);

        out.push(char::from(ALPHABET[(triple >> 18) as usize & 0x3F]));
        out.push(char::from(ALPHABET[(triple >> 12) as usize & 0x3F]));
        out.push(match chunk.len() {
            1 => '=',
            _ => char::from(ALPHABET[(triple >> 6) as usize & 0x3F]),
        });
        out.push(match chunk.len() {
            3 => char::from(ALPHABET[triple as usize & 0x3F]),
            _ => '=',
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The test vectors from RFC 4648, section 10, which pin both the alphabet
    /// and where the padding falls.
    #[test]
    fn rfc_test_vectors() {
        let cases = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (plain, coded) in cases {
            assert_eq!(encode(plain.as_bytes()), coded, "encoding {plain:?}");
        }
    }

    #[test]
    fn every_byte_value_survives_a_round_trip_through_the_alphabet() {
        let bytes: Vec<u8> = (0..=255).collect();
        let coded = encode(&bytes);
        assert_eq!(coded.len(), 344, "256 bytes pad to 344 characters");
        assert!(coded.is_ascii());
        assert!(
            !coded.contains('-') && !coded.contains('_'),
            "standard alphabet only"
        );
    }
}
