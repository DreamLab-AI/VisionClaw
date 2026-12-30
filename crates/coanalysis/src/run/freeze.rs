//! The freeze (`PROTOCOL.md` section 12): code, protocol, toolchain and snapshot.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::synthetic::{Effort, Row};
use super::QUESTION;
use crate::hex;

#[path = "../freeze_files.rs"]
mod freeze_files;
pub(super) use freeze_files::FROZEN;

/// Digest of the registered snapshot (`PROTOCOL-debian.md` section 2).
pub const REGISTERED_SNAPSHOT: &str =
    "862f4ce03b9a7eb9f8f7fac64c2ea0f5fe78cdb09dcb0407f9f7b5e606c986e1";

/// The compiler that built this program, as `rustc -vV` names it.
pub const TOOLCHAIN: &str = env!("COANALYSIS_TOOLCHAIN");

/// The frozen files this program was built from.
const BUILT_FROM: &str = env!("COANALYSIS_CODE_DIGEST");

/// Profile, target, optimisation and compiler flags of this program.
const BUILD: &str = env!("COANALYSIS_BUILD");

/// A digest of what the maths library of this machine gives for the functions the
/// scores use. It is linked when the program starts, so no file here covers it.
fn maths() -> String {
    let mut hasher = Sha256::new();
    for i in 1..=4_096_u32 {
        // Not computed by the compiler.
        let x = std::hint::black_box(f64::from(i) * 0.37 + 1.0 / f64::from(i));
        for y in [x.ln(), x.ln_1p(), (-x / 64.0).exp(), x.sqrt(), x.powi(2)] {
            hasher.update(y.to_bits().to_le_bytes());
        }
    }
    hex(&hasher.finalize())
}

/// The first line of `synthetic-tests.md` that matters: which code it is for.
fn code_line(code: &str) -> String {
    format!("Code and protocol `{code}`, as in `FREEZE.json`. Nothing here comes from the corpus.")
}

/// The text of `synthetic-tests.md`: a table of section 14 for this code.
#[must_use]
pub fn synthetic_tests_text(code: &str, table: &str) -> String {
    format!(
        "# Synthetic tests of `PROTOCOL.md` section 14 on whole vaults\n\n{}\n\n{table}",
        code_line(code)
    )
}

/// Check that `synthetic-tests.md` is for `code` and has every row, at its
/// registered size, passed.
///
/// # Errors
/// [`FreezeError::Tests`].
pub fn check_synthetic_tests(text: &str, code: &str) -> Result<(), FreezeError> {
    if !text.lines().any(|line| line == code_line(code)) {
        return Err(FreezeError::Tests("they are not of this code".into()));
    }
    let effort = Effort::registered();
    for row in Row::ALL {
        let vaults = if row.repeats() { effort.vaults } else { 1 };
        let start = format!("| {} | {vaults} | {} |", row.name(), effort.size.pages());
        let passed = |line: &str| line.starts_with(&start) && line.ends_with("| yes |");
        if text.lines().filter(|line| passed(line)).count() != 1 {
            let why = format!("the row {} is missing, too small or failed", row.name());
            return Err(FreezeError::Tests(why));
        }
    }
    Ok(())
}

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
    /// The fixed string `coanalysis-debian-1`.
    pub question: String,
    /// SHA-256 over the sorted (path, SHA-256) list of the crate's sources and
    /// tests, `Cargo.lock`, `PROTOCOL.md`, and the sources of `vault-core` and
    /// `vault`.
    pub code: String,
    /// The compiler.
    pub toolchain: String,
    /// Profile, target, optimisation and compiler flags.
    pub build: String,
    /// A digest of results of the system's maths library.
    pub maths: String,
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
    /// The table of the synthetic tests is not that of the code, or not whole.
    Tests(String),
    /// This part differs from the committed freeze.
    Differs(&'static str),
}

impl fmt::Display for FreezeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(e) => write!(f, "a frozen file cannot be read: {e}"),
            Self::Stale => write!(f, "this program is older than its sources: build it again"),
            Self::Missing(why) => write!(f, "no usable committed freeze: {why}"),
            Self::Tests(why) => write!(
                f,
                "synthetic-tests.md does not hold for this freeze: {why}; run `coanalysis \
                 synthetic-tests` again and commit its table"
            ),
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
            build: BUILD.to_owned(),
            maths: maths(),
            snapshot: snapshot.to_owned(),
        })
    }

    /// The text of `FREEZE.json`.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a few strings") + "\n"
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
            ("build", self.build == other.build),
            ("maths library", self.maths == other.maths),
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
        assert_eq!(differs(&|f| f.build = "x".into()), "build");
        assert_eq!(differs(&|f| f.maths = "x".into()), "maths library");
        assert_eq!(differs(&|f| f.snapshot = "x".into()), "snapshot");
        assert!(matches!(freeze.compare("{}"), Err(FreezeError::Missing(_))));
        for part in ["; optimisation ", " for ", "flags "] {
            assert!(freeze.build.contains(part), "{}", freeze.build);
        }
    }

    #[test]
    fn the_synthetic_tests_must_be_whole_and_of_this_code() {
        let rows: Vec<String> = Row::ALL
            .iter()
            .map(|row| {
                let vaults = if row.repeats() { 20 } else { 1 };
                format!("| {} | {vaults} | 9900 | 10000 | x | yes |\n", row.name())
            })
            .collect();
        let good = synthetic_tests_text("one", &rows.concat());
        assert!(check_synthetic_tests(&good, "one").is_ok());
        for (text, code) in [
            (String::new(), "one"),
            (good.clone(), "two"),
            (good.replace("| x | yes |", "| x | **no** |"), "one"),
            (good.replacen("| 20 |", "| 2 |", 1), "one"),
            (good.replacen("| 9900 |", "| 900 |", 1), "one"),
            (good.replace(&rows[8], ""), "one"),
        ] {
            let result = check_synthetic_tests(&text, code);
            assert!(matches!(result, Err(FreezeError::Tests(_))), "{text}");
        }
    }
}
