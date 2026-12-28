//! One generator per purpose (`PROTOCOL.md` section 12).
//!
//! A purpose such as `bootstrap` or `shuffle/S1/0` seeds a ChaCha20 generator
//! with SHA-256 of `coanalysis-1|<master>|<purpose>`. Work that is split over
//! threads takes one ChaCha stream per item, numbered by the item's index, so
//! that no result depends on which thread did what.

use rand::SeedableRng;
pub use rand_chacha::ChaCha20Rng;
use sha2::{Digest, Sha256};

/// Name of the run, the first part of every seed text.
pub const RUN: &str = "coanalysis-1";

/// Master seed of the protocol.
pub const MASTER: u64 = 20_261_228;

/// Purpose of the shuffle of the eligible pairs (section 4.4).
pub const SAMPLE: &str = "sample";

/// Purpose of every draw of the matching (section 5).
pub const MATCH: &str = "match";

/// Purpose of the page bootstrap (section 9).
pub const BOOTSTRAP: &str = "bootstrap";

/// Purpose of one chain of one shuffle: `shuffle/<s>/<r>`, `r` counted from 0.
#[must_use]
pub fn shuffle_purpose(shuffle: &str, chain: usize) -> String {
    format!("shuffle/{shuffle}/{chain}")
}

/// Purpose of one planted leak: `plant/<type>/<k>`, `type` being the plant's name
/// in section 7.4 in lower case and `k` counted from 0.
#[must_use]
pub fn plant_purpose(plant: &str, k: usize) -> String {
    format!("plant/{plant}/{k}")
}

/// Purpose of the draws of section 8.3 on the last state of one chain:
/// `graph/<s>/<r>`.
#[must_use]
pub fn graph_purpose(shuffle: &str, chain: usize) -> String {
    format!("graph/{shuffle}/{chain}")
}

/// Purpose of the draws of 8.3 on `Γ`, version *all links*.
pub const GRAPH_ALL: &str = "graph/all";

/// Purpose of the draws of 8.3 on `Γ`, version *eligible links*.
pub const GRAPH_ELIGIBLE: &str = "graph/eligible";

/// Purpose of the unlinked pairs of section 8.4.
pub const OPEN: &str = "open";

/// Derives every generator of a run from its master seed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seeds {
    master: u64,
    /// Put before every purpose: empty, or `test/rehearsal/`.
    prefix: &'static str,
}

impl Default for Seeds {
    /// The protocol's master seed, [`MASTER`].
    fn default() -> Self {
        Self::new(MASTER)
    }
}

impl Seeds {
    /// Seeds derived from `master`.
    #[must_use]
    pub fn new(master: u64) -> Self {
        Self { master, prefix: "" }
    }

    /// The seeds of a rehearsal: every purpose of the run behind
    /// `test/rehearsal/`, since tests use purposes that begin with `test/`
    /// (section 12). No generator of the registered run is ever used on another
    /// vault, nor one of these on the registered corpus.
    #[must_use]
    pub fn rehearsal() -> Self {
        Self {
            master: MASTER,
            prefix: "test/rehearsal/",
        }
    }

    /// Whether these are the registered seeds.
    #[must_use]
    pub fn are_registered(&self) -> bool {
        *self == Self::default()
    }

    /// The 32-byte seed of a purpose.
    #[must_use]
    pub fn seed(&self, purpose: &str) -> [u8; 32] {
        Sha256::digest(format!("{RUN}|{}|{}{purpose}", self.master, self.prefix)).into()
    }

    /// The generator of a purpose, at the start of ChaCha stream 0.
    #[must_use]
    pub fn generator(&self, purpose: &str) -> ChaCha20Rng {
        ChaCha20Rng::from_seed(self.seed(purpose))
    }

    /// The generator of item `index` of a purpose: the purpose's key with
    /// ChaCha stream number `index`. Index 0 equals [`Seeds::generator`].
    #[must_use]
    pub fn indexed(&self, purpose: &str, index: u64) -> ChaCha20Rng {
        let mut generator = self.generator(purpose);
        generator.set_stream(index);
        generator
    }
}

#[cfg(test)]
mod tests {
    use rand::RngCore;

    use super::*;

    #[test]
    fn seed_is_the_sha256_of_the_registered_text() {
        // printf 'coanalysis-1|20261228|bootstrap' | sha256sum
        assert_eq!(
            crate::hex(&Seeds::default().seed(BOOTSTRAP)),
            "9d00d83c3b8b8234159f1283657d2bb1f7f49ba2308158bee2210315396ac311"
        );
        // printf 'coanalysis-1|20261228|shuffle/S1/0' | sha256sum
        assert_eq!(
            crate::hex(&Seeds::default().seed(&shuffle_purpose("S1", 0))),
            "852b7604c98ac6faee5c56ec2ef5c2e4344ffa5585c3a333ab1127368b658ba9"
        );
    }

    #[test]
    fn generator_is_chacha20() {
        // Key 0, nonce 0, block 0: RFC 8439 appendix A.1, test vector 1.
        let mut block = [0; 16];
        ChaCha20Rng::from_seed([0; 32]).fill_bytes(&mut block);
        assert_eq!(crate::hex(&block), "76b8e0ada0f13d90405d6ae55386bd28");
    }

    #[test]
    fn purposes_and_indices_give_different_streams() {
        let seeds = Seeds::default();
        let first = |mut g: ChaCha20Rng| g.next_u64();
        assert_eq!(first(seeds.generator("a")), first(seeds.indexed("a", 0)));
        assert_ne!(first(seeds.indexed("a", 0)), first(seeds.indexed("a", 1)));
        assert_ne!(first(seeds.generator("a")), first(seeds.generator("b")));
        assert_ne!(
            first(seeds.generator("a")),
            first(Seeds::new(1).generator("a"))
        );
        assert_eq!(
            first(Seeds::rehearsal().generator("a")),
            first(seeds.generator("test/rehearsal/a"))
        );
        assert!(seeds.are_registered() && !Seeds::rehearsal().are_registered());
    }
}
