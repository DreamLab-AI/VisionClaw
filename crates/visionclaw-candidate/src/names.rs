//! Strings with a rule: a value of one of these types has passed its check.

use crate::CandidateError;

/// A checked string: `new`, `as_str`, `Display`, `FromStr`, and serde that
/// checks on reading.
macro_rules! checked_string {
    ($(#[$meta:meta])* $name:ident, $what:literal, $rule:literal, $check:expr) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            /// Checks `text` and takes it as it is; nothing is rewritten.
            ///
            /// # Errors
            /// [`CandidateError::InvalidText`] if it breaks the rule above.
            pub fn new(text: impl Into<String>) -> Result<Self, CandidateError> {
                let text = text.into();
                let check: fn(&str) -> bool = $check;
                if check(&text) {
                    Ok(Self(text))
                } else {
                    Err(CandidateError::InvalidText { what: $what, rule: $rule })
                }
            }

            /// The text.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl std::str::FromStr for $name {
            type Err = CandidateError;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Self::new(s)
            }
        }

        impl TryFrom<String> for $name {
            type Error = CandidateError;
            fn try_from(text: String) -> Result<Self, Self::Error> {
                Self::new(text)
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0
            }
        }
    };
}

checked_string! {
    /// The name of a page, as `page_name_from_repo_path` of `visionclaw-domain`
    /// gives it: not blank, at most 1,024 bytes, no control characters.
    ///
    /// It is compared and hashed byte for byte, without Unicode normalisation:
    /// two spellings of one word that differ in bytes are two names.
    PageName, "page name", "not blank, at most 1024 bytes, no control characters",
    |s| !s.trim().is_empty() && s.len() <= 1024 && !s.chars().any(char::is_control)
}

checked_string! {
    /// The declared name of a relation, such as `related-to` or `explicit_link`:
    /// a letter, then letters, digits, `-` and `_`, at most 64. Inverses are
    /// merged before this. `unstated` is not a name: see [`Relation`](crate::Relation).
    RelationName, "relation name",
    "a letter, then letters, digits, - and _, at most 64, and not the word unstated",
    |s| s.len() <= 64
        && s != "unstated"
        && s.starts_with(|c: char| c.is_ascii_alphabetic())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

checked_string! {
    /// A short machine name: a method, a version, a corpus generation or a
    /// room. A letter or digit, then letters, digits and `. _ : / + -`, at most
    /// 128. It has no spaces, so it cannot carry a sentence.
    Token, "token", "a letter or digit, then letters, digits and . _ : / + -, at most 128",
    |s| s.len() <= 128
        && s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._:/+-".contains(&b))
}

checked_string! {
    /// The address of a source outside the corpus: `http://` or `https://`,
    /// visible ASCII characters only, at most 2,048. Nothing here fetches it.
    WebUrl, "web address", "http:// or https://, visible ASCII characters only, at most 2048",
    |s| s.len() <= 2048
        && s.strip_prefix("https://")
            .or_else(|| s.strip_prefix("http://"))
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '['))
        && s.bytes().all(|b| b.is_ascii_graphic())
}

checked_string! {
    /// A person's public key: 64 lowercase hexadecimal digits (BIP-340 x-only).
    PublicKey, "public key", "64 lowercase hexadecimal digits",
    |s| s.len() == 64 && is_lower_hex(s)
}

checked_string! {
    /// The identifier of a candidate, `urn:visionclaw:candidate:sha256-12-` and
    /// 12 lowercase hexadecimal digits.
    ///
    /// This type only checks an identifier that the server has minted. The one
    /// constructor is `candidate()` in `visionclaw-domain` (ADR-2021).
    CandidateId, "candidate identifier",
    "urn:visionclaw:candidate:sha256-12- and 12 lowercase hexadecimal digits",
    |s| s.strip_prefix("urn:visionclaw:candidate:sha256-12-")
        .is_some_and(|hex| hex.len() == 12 && is_lower_hex(hex))
}

fn is_lower_hex(s: &str) -> bool {
    s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_names_are_kept_as_they_are() {
        for good in [
            "Tea",
            "Tea/Green Tea",
            " leading",
            "caf\u{e9}",
            "\u{8336}",
            "a.b (c)",
        ] {
            assert_eq!(PageName::new(good).map(String::from), Ok(good.to_string()));
        }
        for bad in ["", "  ", "a\nb", "a\u{0}b", &"x".repeat(1025)] {
            assert!(PageName::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn relation_names_cover_the_declared_forms() {
        for good in ["related-to", "explicit_link", "elevatedFrom", "is-a"] {
            assert!(RelationName::new(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "unstated",
            "vc:relatesTo",
            "has part",
            "-a",
            "1a",
            &"x".repeat(65),
        ] {
            assert!(RelationName::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_token_is_not_a_sentence() {
        for good in [
            "shared-neighbours",
            "1.0.0",
            "git:0a1b2c",
            "urn:visionclaw:room:x",
        ] {
            assert!(Token::new(good).is_ok(), "{good}");
        }
        for bad in ["", "two words", "caf\u{e9}", ".x", "a\n", &"x".repeat(129)] {
            assert!(Token::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn only_web_addresses_pass() {
        for good in [
            "https://example.org/a?b=c#d",
            "http://example.org",
            "https://[::1]/",
        ] {
            assert!(WebUrl::new(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            "https://",
            "javascript:alert(1)",
            "file:///x",
            "https://a b",
            "https:///x",
        ] {
            assert!(WebUrl::new(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn identifiers_and_keys_have_one_form() {
        assert!(CandidateId::new("urn:visionclaw:candidate:sha256-12-0123456789ab").is_ok());
        for bad in [
            "urn:visionclaw:candidate:sha256-12-0123456789AB",
            "urn:visionclaw:candidate:sha256-12-0123456789a",
            "urn:visionclaw:candidate:0123456789ab",
            "urn:visionclaw:execution:sha256-12-0123456789ab",
        ] {
            assert!(CandidateId::new(bad).is_err(), "{bad}");
        }
        assert!(PublicKey::new("a".repeat(64)).is_ok());
        assert!(PublicKey::new("A".repeat(64)).is_err());
        assert!(PublicKey::new("a".repeat(63)).is_err());
    }

    #[test]
    fn reading_checks_and_does_not_repeat_the_text() {
        let error = serde_json::from_str::<PageName>("\"secret\\u0000page\"").unwrap_err();
        assert!(
            error.to_string().contains("not a valid page name"),
            "{error}"
        );
        assert!(!error.to_string().contains("secret"), "{error}");
    }
}
