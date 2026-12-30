//! One ChaCha20 generator per purpose, seeded with SHA-256 of its text.

use rand::SeedableRng;
use rand_chacha::ChaCha20Rng;
use sha2::{Digest, Sha256};

/// Name of the run and its master seed, the first parts of every seed text.
pub const RUN: &str = "later-links-1|20261231";

/// The generators of a step: those of a rehearsal are never used in the run.
#[derive(Debug, Clone)]
pub struct Seeds {
    /// Name of the step, such as `rehearsal`.
    pub step: String,
}

impl Seeds {
    /// Stream `index` of a purpose.
    #[must_use]
    pub fn indexed(&self, purpose: &str, index: u64) -> ChaCha20Rng {
        let text = format!("{RUN}|{}|{purpose}", self.step);
        let mut rng = ChaCha20Rng::from_seed(Sha256::digest(text).into());
        rng.set_stream(index);
        rng
    }
}
