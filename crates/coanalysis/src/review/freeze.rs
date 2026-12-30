//! What must be the same from the synthetic tests to the report
//! (`PROTOCOL-BLIND-REVIEW.md` section 11), and the owner's decisions.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::synthetic::Row;
use super::{Error, QUESTION};
use crate::hex;
use crate::run::review_log::RULES;
use crate::run::{crates_dir, Freeze, FreezeError};

/// Where each reviewer works (OWNER DECISION 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Place {
    /// On the machine that holds the private folder.
    ThisMachine,
    /// On their own; the pack is handed to them.
    HandedOver,
}

/// Which snapshot is reviewed (OWNER DECISION 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Which {
    /// That of the recovery test.
    Recovery,
    /// A new one.
    Fresh,
}

/// The answers to the numbered OWNER DECISIONS of the rules. A real review does not
/// start without a file of them; made-up data uses [`Decisions::made_up`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decisions {
    /// 1: how many reviewers, from 2 to 4.
    pub reviewers: u8,
    /// 2: whether the owner is one of them.
    pub owner_reviews: bool,
    /// 3: whether outside sources may be consulted.
    pub outside_sources: bool,
    /// 4: the smallest useful gain, in hundredths: 5, 10 or 15.
    pub margin_percent: u8,
    /// 5: which snapshot.
    pub snapshot: Which,
    /// 6: where the reviewers work.
    pub place: Place,
}

impl Decisions {
    /// The defaults for made-up data. They decide nothing for the real corpus.
    #[must_use]
    pub fn made_up() -> Self {
        Self {
            reviewers: 2,
            owner_reviews: false,
            outside_sources: true,
            margin_percent: 5,
            snapshot: Which::Recovery,
            place: Place::ThisMachine,
        }
    }

    /// Read a file of decisions.
    ///
    /// # Errors
    /// [`Error::Input`] if one is missing, unknown or out of range.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let read: Self = serde_json::from_str(text)
            .map_err(|_| Error::Input("the file does not hold every OWNER DECISION"))?;
        if !(2..=4).contains(&read.reviewers) {
            return Err(Error::Input("there must be 2 to 4 reviewers"));
        }
        if ![5, 10, 15].contains(&read.margin_percent) {
            return Err(Error::Input("the margin must be 5, 10 or 15 hundredths"));
        }
        Ok(read)
    }

    /// The smallest useful gain as a share.
    #[must_use]
    pub fn margin(&self) -> f64 {
        f64::from(self.margin_percent) / 100.0
    }
}

/// The freeze of a review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewFreeze {
    /// The fixed string `coanalysis-blind-1`.
    pub question: String,
    /// The commit that last changed the rules on the public branch.
    pub rules_commit: String,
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
    /// SHA-256 over the pairs that somebody was shown before, sorted, so that the
    /// list cannot be drawn again with others left out.
    pub seen: String,
    /// The owner's decisions.
    pub decisions: Decisions,
}

/// The digest of the pairs seen before, whatever their order.
#[must_use]
pub fn seen_digest(seen: &[[String; 2]]) -> String {
    let mut lines: Vec<String> = seen
        .iter()
        .map(|[p, q]| {
            let pair = if p <= q { [p, q] } else { [q, p] };
            serde_json::to_string(&pair).expect("two strings") + "\n"
        })
        .collect();
    lines.sort();
    lines.dedup();
    hex(&Sha256::digest(lines.concat()))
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
fn shared() -> std::io::Result<String> {
    let crates = crates_dir();
    let mut files = Vec::new();
    for name in ["visionclaw-candidate/src", "visionclaw-domain/src"] {
        collect(&crates.join(name), &mut files)?;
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

impl ReviewFreeze {
    /// Compute the freeze of this program, its sources, the rules beside them, a
    /// snapshot digest, the pairs seen before and the decisions.
    ///
    /// # Errors
    /// [`FreezeError`], as for the recovery test.
    pub fn compute(
        snapshot: &str,
        rules_commit: &str,
        seen: &[[String; 2]],
        decisions: &Decisions,
    ) -> Result<Self, FreezeError> {
        let of = Freeze::compute(snapshot)?;
        let crates = crates_dir();
        let root = crates.parent().unwrap_or(&crates);
        let rules = std::fs::read(root.join(RULES)).map_err(FreezeError::Read)?;
        Ok(Self {
            question: QUESTION.to_owned(),
            rules_commit: rules_commit.to_owned(),
            rules: hex(&Sha256::digest(rules)),
            code: of.code,
            shared: shared().map_err(FreezeError::Read)?,
            toolchain: of.toolchain,
            build: of.build,
            maths: of.maths,
            snapshot: of.snapshot,
            seen: seen_digest(seen),
            decisions: decisions.clone(),
        })
    }

    /// The text of `FREEZE.json`.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("plain data") + "\n"
    }

    /// The digest of the log: SHA-256 of [`ReviewFreeze::to_json`].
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
    format!("Code `{code}`, as in `FREEZE.json`. Nothing here comes from the corpus.")
}

/// The text of the review's `synthetic-tests.md`.
#[must_use]
pub fn table_text(code: &str, table: &str) -> String {
    format!(
        "# Synthetic tests of `PROTOCOL-BLIND-REVIEW.md` section 12\n\n{}\n\n{table}",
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

    #[test]
    fn every_decision_must_be_made() {
        let whole = serde_json::to_value(Decisions::made_up()).unwrap();
        let parse = |value: &serde_json::Value| Decisions::parse(&value.to_string());
        assert_eq!(parse(&whole).unwrap(), Decisions::made_up());
        for name in whole.as_object().unwrap().keys() {
            let mut less = whole.clone();
            less.as_object_mut().unwrap().remove(name);
            assert!(parse(&less).is_err(), "{name}");
        }
        for (name, value) in [("reviewers", 1), ("reviewers", 5), ("margin_percent", 7)] {
            let mut other = whole.clone();
            other[name] = value.into();
            assert!(parse(&other).is_err(), "{name} {value}");
        }
    }

    #[test]
    fn a_change_of_rules_code_or_decision_gives_another_freeze() {
        let decisions = Decisions::made_up();
        let freeze = ReviewFreeze::compute("one", "commit", &[], &decisions).unwrap();
        let other = ReviewFreeze::compute("one", "another", &[], &decisions).unwrap();
        assert_ne!(freeze.digest(), other.digest());
        assert!(freeze.may_finish(&other).is_ok());
        let pair = |p: &str, q: &str| [p.to_owned(), q.to_owned()];
        assert_ne!(seen_digest(&[]), seen_digest(&[pair("a", "b")]));
        assert_eq!(
            seen_digest(&[pair("b", "a")]),
            seen_digest(&[pair("a", "b")])
        );
        let mut changed = freeze.clone();
        changed.code = "x".into();
        assert!(freeze.may_finish(&changed).is_err());
        let more = Decisions {
            reviewers: 3,
            ..decisions
        };
        let other = ReviewFreeze::compute("one", "commit", &[], &more).unwrap();
        assert_ne!(freeze.digest(), other.digest());
    }
}
