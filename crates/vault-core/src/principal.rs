//! Principal keys (ADR-VG-011): the `did:nostr:<hex>` form a stamp's `by`
//! carries.
//!
//! A principal is one x-only secp256k1 public key, spelt `did:nostr:` plus 64
//! lowercase hexadecimal characters.

/// The `did:nostr:` prefix of a principal DID.
pub const DID_NOSTR: &str = "did:nostr:";

/// `true` when `s` is exactly 64 lowercase hexadecimal characters.
#[must_use]
pub fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The 64-hex body of a `did:nostr:` DID, or `None` when `did` is not one or
/// its body is not 64 lowercase hex characters.
#[must_use]
pub fn did_body(did: &str) -> Option<&str> {
    did.strip_prefix(DID_NOSTR).filter(|body| is_hex64(body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_64_lowercase_hex_characters_are_a_key() {
        let hex = "d598abc6edefc37e10523aec4c00f8d9674a93791aa34a1db03bfa9b60b9f246";
        assert_eq!(did_body(&format!("did:nostr:{hex}")), Some(hex));
        for bad in [
            "did:nostr:not-hex".to_owned(),
            format!("did:nostr:{}", hex.to_uppercase()),
            format!("did:nostr:{}", &hex[1..]),
            hex.to_owned(),
        ] {
            assert_eq!(did_body(&bad), None, "{bad}");
        }
    }
}
