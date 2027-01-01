//! What must be the same from the synthetic tests to the report
//! (`PROTOCOL-MODEL-SCREEN.md` sections 4 and 10).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::beacon::{self, first_round, Beacon, DELAY};
use super::calls::prompt_digests;
use super::runner::Context;
use super::seen::Seen;
use super::synthetic::Row;
use super::{Error, HEADLINE, QUESTION};
use crate::hex;
use crate::run::screen_log::{Registered, RULES, SHARED};
use crate::run::{crates_dir, seconds, Freeze, FreezeError};

/// Where the seed of a real screen comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seed {
    /// The commit that fixed the rules and the code.
    pub registered: Registered,
    /// The public random value that came after it.
    pub beacon: Beacon,
}

impl Seed {
    /// The round that a commit must use: the first at or after the time that GitHub
    /// gives for its push, plus [`DELAY`]. So it was not out when the commit was pushed,
    /// and the time that a commit carries changes nothing.
    ///
    /// # Errors
    /// [`Error::Beacon`] if the time of the push cannot be read.
    pub fn round(registered: &Registered) -> Result<u64, Error> {
        let pushed = seconds(&registered.pushed)
            .ok_or_else(|| Error::Beacon("the time of the push cannot be read".to_owned()))?;
        Ok(first_round(pushed + DELAY))
    }

    /// Check that the round is the one that the push fixes, and that its value is the
    /// true one.
    ///
    /// # Errors
    /// [`Error::Beacon`].
    pub fn check(&self) -> Result<(), Error> {
        if self.beacon.round != Self::round(&self.registered)? {
            let why = "it is not the round that the push of the registering commit fixes";
            return Err(Error::Beacon(why.to_owned()));
        }
        self.beacon.check()
    }

    /// The master seed of a question under this code ([`beacon::master`]).
    #[must_use]
    pub fn master(&self, question: &str, code: &str) -> u64 {
        beacon::master(question, &self.registered.commit, code, &self.beacon)
    }
}

/// The freeze of a screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenFreeze {
    /// The fixed string `coanalysis-model-screen-1`.
    pub question: String,
    /// What the seed comes from; nothing for made-up data.
    pub seed: Option<Seed>,
    /// SHA-256 of the rules.
    pub rules: String,
    /// As in `Freeze::code`: the crate, its tests and the parser.
    pub code: String,
    /// SHA-256 over the two crates that name pages and carry the label.
    pub shared: String,
    /// The compiler.
    pub toolchain: String,
    /// Profile, target, optimisation and compiler flags.
    pub build: String,
    /// A digest of results of the system's maths library.
    pub maths: String,
    /// The snapshot digest.
    pub snapshot: String,
    /// The salted digest of the pairs seen before, which the rules name too
    /// ([`Seen::digest`]). How many there are is not said: it is a figure of the corpus.
    pub seen: String,
    /// SHA-256 of each prompt.
    pub prompts: BTreeMap<String, String>,
    /// The program that asks the models, its flags, and what it gives them.
    pub context: Context,
}

/// Every file under `path`.
fn collect(path: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if path.is_dir() {
        for entry in std::fs::read_dir(path)? {
            collect(&entry?.path(), out)?;
        }
    } else {
        out.push(path.to_path_buf());
    }
    Ok(())
}

/// SHA-256 over path and content of the sources of the two shared crates.
pub(crate) fn shared() -> std::io::Result<String> {
    let crates = crates_dir();
    let root = crates.parent().unwrap_or(&crates).to_path_buf();
    let mut files = Vec::new();
    for name in SHARED {
        collect(&root.join(name), &mut files)?;
    }
    files.sort();
    let mut hasher = Sha256::new();
    for file in files {
        let path = file.strip_prefix(&crates).unwrap_or(&file);
        let digest = hex(&Sha256::digest(std::fs::read(&file)?));
        hasher.update(format!("{digest}  {}\n", path.display()));
    }
    Ok(hex(&hasher.finalize()))
}

impl ScreenFreeze {
    /// Compute the freeze of this program, its sources, the rules beside them, a
    /// snapshot digest and the pairs seen before, with a context that a probe found
    /// and the seed.
    ///
    /// # Errors
    /// [`FreezeError`], as for the recovery test.
    pub fn compute(
        snapshot: &str,
        seen: &Seen,
        context: &Context,
        seed: Option<Seed>,
    ) -> Result<Self, FreezeError> {
        let of = Freeze::compute(snapshot)?;
        let crates = crates_dir();
        let root = crates.parent().unwrap_or(&crates);
        let rules = std::fs::read(root.join(RULES)).map_err(FreezeError::Read)?;
        Ok(Self {
            question: QUESTION.to_owned(),
            seed,
            rules: hex(&Sha256::digest(rules)),
            code: of.code,
            shared: shared().map_err(FreezeError::Read)?,
            toolchain: of.toolchain,
            build: of.build,
            maths: of.maths,
            snapshot: of.snapshot,
            seen: seen.digest(),
            prompts: prompt_digests(),
            context: context.clone(),
        })
    }

    /// The master seed. Made-up data has one that never changes, so that a made-up
    /// vault keeps its list when the code does.
    #[must_use]
    pub fn master(&self) -> u64 {
        match &self.seed {
            Some(seed) => seed.master(QUESTION, &self.code),
            None => 20_261_230,
        }
    }

    /// The text of `model-screen-freeze.json`.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("plain data") + "\n"
    }

    /// The digest of the log: SHA-256 of [`ScreenFreeze::to_json`].
    #[must_use]
    pub fn digest(&self) -> String {
        hex(&Sha256::digest(self.to_json()))
    }

    /// Whether this program may finish what was begun under `begun`: the same code
    /// on the same kind of machine. The rules may have gained a dated entry since.
    ///
    /// # Errors
    /// [`FreezeError::Differs`] with the first part that differs.
    pub fn may_finish(&self, begun: &Self) -> Result<(), FreezeError> {
        for (part, same) in [
            (
                "code",
                self.code == begun.code && self.shared == begun.shared,
            ),
            ("toolchain", self.toolchain == begun.toolchain),
            ("build", self.build == begun.build),
            ("maths library", self.maths == begun.maths),
        ] {
            if !same {
                return Err(FreezeError::Differs(part));
            }
        }
        Ok(())
    }
}

fn code_line(code: &str) -> String {
    format!("Code `{code}`, as in `model-screen-freeze.json`. Nothing here comes from the corpus.")
}

/// The text of the screen's table of synthetic tests.
#[must_use]
pub fn table_text(code: &str, table: &str) -> String {
    format!(
        "# Synthetic tests of `PROTOCOL-MODEL-SCREEN.md` section 11\n\n**{HEADLINE}** The \
         answers here are simulated: no model was asked either.\n\n{}\n\n{table}",
        code_line(code)
    )
}

/// Check that a table is of this code and that every row passed at full size.
///
/// # Errors
/// [`FreezeError::Tests`].
pub fn check_table(text: &str, code: &str) -> Result<(), FreezeError> {
    if !text.lines().any(|line| line == code_line(code)) {
        return Err(FreezeError::Tests("they are not of this code".into()));
    }
    for row in Row::ALL {
        let start = format!("| {} | {} |", row.name(), row.pages());
        let passed = |line: &&str| line.starts_with(&start) && line.ends_with("| yes |");
        if text.lines().filter(passed).count() != 1 {
            let why = format!("the row {} is missing, too small or failed", row.name());
            return Err(FreezeError::Tests(why));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Round 1,000 of the beacon was due at 15:59:24 on 23 August 2023, 6 hours after
    /// this push.
    const PUSHED: &str = "2023-08-23T09:59:24Z";

    fn seed() -> Seed {
        let registered = Registered {
            commit: "c".into(),
            pushed: PUSHED.into(),
            commits: 1,
        };
        Seed {
            beacon: Beacon {
                chain: beacon::CHAIN.into(),
                round: Seed::round(&registered).unwrap(),
                randomness: "fe290beca10872ef2fb164d2aa4442de4566183ec51c56ff3cd603d930e54fdd"
                    .into(),
                signature: "b44679b9a59af2ec876b1a6b1ad52ea9b1615fc3982b19576350f93447cb1125e34\
                            2b73a8dd2bacbe47e4b6b63ed5e39"
                    .into(),
            },
            registered,
        }
    }

    #[test]
    fn the_time_of_the_push_fixes_the_round() {
        let good = seed();
        assert_eq!(good.beacon.round, 1_000);
        good.check().unwrap();
        let why = |seed: &Seed| seed.check().unwrap_err().to_string();
        let mut later = good.clone();
        later.registered.pushed = "2023-08-23T10:00:24Z".into();
        assert!(why(&later).contains("not the round"));
        later.registered.pushed = "yesterday".into();
        assert!(why(&later).contains("cannot be read"));
        let mut false_value = good;
        false_value.beacon.randomness.replace_range(..2, "00");
        assert!(why(&false_value).contains("signature"));
    }

    #[test]
    fn a_change_of_code_context_or_seen_pairs_gives_another_freeze() {
        let context = Context::none();
        let of = |seen: &Seen, context: &Context| {
            ScreenFreeze::compute("one", seen, context, None).unwrap()
        };
        let freeze = of(&Seen::none(), &context);
        let pair = ["a".to_owned(), "b".to_owned()];
        let seen = Seen::new([pair], [0; 32]).unwrap();
        assert_ne!(freeze.digest(), of(&seen, &context).digest());
        let mut newer = context;
        newer.version = "another".into();
        assert_ne!(freeze.digest(), of(&Seen::none(), &newer).digest());
        let mut changed = freeze.clone();
        changed.code = "x".into();
        assert!(freeze.may_finish(&changed).is_err());
        assert!(freeze.may_finish(&freeze).is_ok());
    }
}
