//! The freeze (`PROTOCOL.md` section 12): code, protocol, toolchain and snapshot.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::QUESTION;
use crate::hex;

#[path = "../freeze_files.rs"]
mod freeze_files;

/// Digest of the registered snapshot (`results/census.json`).
pub const REGISTERED_SNAPSHOT: &str =
    "ec968ec12e304adbfc9d1f05e62572cb6ddeb147bccb37fc8a99332e6739b315";

/// The compiler that built this program, as `rustc -vV` names it.
pub const TOOLCHAIN: &str = env!("COANALYSIS_TOOLCHAIN");

/// The frozen files this program was built from.
const BUILT_FROM: &str = env!("COANALYSIS_CODE_DIGEST");

/// The directory `crates/` this program was built in.
#[must_use]
pub fn crates_dir() -> PathBuf {
    let own = Path::new(env!("CARGO_MANIFEST_DIR"));
    own.parent().unwrap_or(own).to_path_buf()
}

/// What must be the same from the synthetic tests to the scores.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Freeze {
    /// The fixed string `coanalysis-1`.
    pub question: String,
    /// SHA-256 over the sorted (path, SHA-256) list of the crate's sources and
    /// tests, `Cargo.lock`, `PROTOCOL.md`, and the sources of `vault-core` and
    /// `vault`.
    pub code: String,
    /// The compiler.
    pub toolchain: String,
    /// The snapshot digest.
    pub snapshot: String,
}

/// Why a freeze cannot be made or does not hold.
#[derive(Debug)]
pub enum FreezeError {
    /// A frozen file cannot be read.
    Read(std::io::Error),
    /// This program was built from other files than those beside it.
    Stale,
    /// There is no committed freeze, or it cannot be parsed.
    Missing(String),
    /// This part differs from the committed freeze.
    Differs(&'static str),
}

impl fmt::Display for FreezeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(e) => write!(f, "a frozen file cannot be read: {e}"),
            Self::Stale => write!(f, "this program is older than its sources: build it again"),
            Self::Missing(why) => write!(f, "no usable committed freeze: {why}"),
            Self::Differs(part) => write!(f, "the {part} is not the frozen one"),
        }
    }
}

impl std::error::Error for FreezeError {}

impl Freeze {
    /// Compute the freeze of this program, its sources and a snapshot digest.
    ///
    /// # Errors
    /// [`FreezeError::Stale`] if the sources have changed since the build, or
    /// [`FreezeError::Read`].
    pub fn compute(snapshot: &str) -> Result<Self, FreezeError> {
        let code = freeze_files::code_digest(&crates_dir()).map_err(FreezeError::Read)?;
        if code != BUILT_FROM {
            return Err(FreezeError::Stale);
        }
        Ok(Self {
            question: QUESTION.to_owned(),
            code,
            toolchain: TOOLCHAIN.to_owned(),
            snapshot: snapshot.to_owned(),
        })
    }

    /// The text of `FREEZE.json`.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("four strings") + "\n"
    }

    /// The freeze digest of the log: SHA-256 of [`Freeze::to_json`].
    #[must_use]
    pub fn digest(&self) -> String {
        hex(&Sha256::digest(self.to_json()))
    }

    /// Compare with the text of a committed `FREEZE.json`.
    ///
    /// # Errors
    /// [`FreezeError::Missing`], or [`FreezeError::Differs`] with the first part
    /// that differs.
    pub fn compare(&self, committed: &str) -> Result<(), FreezeError> {
        let other: Self =
            serde_json::from_str(committed).map_err(|e| FreezeError::Missing(e.to_string()))?;
        for (part, same) in [
            ("question", self.question == other.question),
            ("code", self.code == other.code),
            ("toolchain", self.toolchain == other.toolchain),
            ("snapshot", self.snapshot == other.snapshot),
        ] {
            if !same {
                return Err(FreezeError::Differs(part));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_changed_part_is_named() {
        let freeze = Freeze::compute("one").unwrap();
        assert!(freeze.compare(&freeze.to_json()).is_ok());
        let differs = |change: &dyn Fn(&mut Freeze)| {
            let mut other = freeze.clone();
            change(&mut other);
            assert_ne!(other.digest(), freeze.digest());
            match freeze.compare(&other.to_json()) {
                Err(FreezeError::Differs(part)) => part,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(differs(&|f| f.code = "x".into()), "code");
        assert_eq!(differs(&|f| f.toolchain = "x".into()), "toolchain");
        assert_eq!(differs(&|f| f.snapshot = "x".into()), "snapshot");
        assert!(matches!(freeze.compare("{}"), Err(FreezeError::Missing(_))));
    }
}
