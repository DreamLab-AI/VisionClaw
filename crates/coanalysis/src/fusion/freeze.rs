//! What must be the same from the synthetic tests to the report
//! (`PROTOCOL-FUSION.md` section 7), and what makes the rules fixed.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::synthetic::Row;
use super::{HEADLINE, QUESTION, REGISTRATION};
use crate::hex;
use crate::run::source::Source;
use crate::run::{crates_dir, Freeze, FreezeError};
use crate::screen::freeze::shared;
use crate::screen::seen::Seen;
use crate::screen::Error;

/// What the line of the rules with their status begins with.
const STATUS: &str = "Status: ";
/// What stands after it, before the date, once they are fixed.
const FIXED: &str = "RULES FIXED ";

/// Refuse real data unless the rules say in their one status line that they are fixed.
///
/// # Errors
/// [`Error::Refused`].
pub fn are_fixed(rules: &str) -> Result<(), Error> {
    let mut lines = rules.lines().filter_map(|line| line.strip_prefix(STATUS));
    match (lines.next(), lines.next()) {
        (Some(status), None) if status.starts_with(FIXED) => Ok(()),
        _ => Err(Error::Refused(
            "the rules are a draft: no real data may be read before they are fixed",
        )),
    }
}

/// The freeze of a fusion test.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FusionFreeze {
    /// The fixed string `coanalysis-fusion-1`.
    pub question: String,
    /// The last public commit that changed the rules or the code. The seed comes from it
    /// and from the code; nothing for made-up data.
    pub rules_commit: Option<String>,
    /// The commit that the snapshot was taken from; nothing for made-up data.
    pub source: Option<Source>,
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
    /// The salted digest of the pairs seen before, which the rules name too.
    pub seen: String,
}

impl FusionFreeze {
    /// Compute the freeze of this program, its sources, the rules beside them, a
    /// snapshot digest and the pairs seen before, with the commit of the rules and the source.
    ///
    /// # Errors
    /// [`FreezeError`], as for the recovery test.
    pub fn compute(
        snapshot: &str,
        seen: &Seen,
        rules_commit: Option<String>,
        source: Option<Source>,
    ) -> Result<Self, FreezeError> {
        let of = Freeze::compute(snapshot)?;
        let crates = crates_dir();
        let root = crates.parent().unwrap_or(&crates);
        let rules = std::fs::read(root.join(REGISTRATION.rules)).map_err(FreezeError::Read)?;
        Ok(Self {
            question: QUESTION.to_owned(),
            rules_commit,
            source,
            rules: hex(&Sha256::digest(rules)),
            code: of.code,
            shared: shared().map_err(FreezeError::Read)?,
            toolchain: of.toolchain,
            build: of.build,
            maths: of.maths,
            snapshot: of.snapshot,
            seen: seen.digest(),
        })
    }

    /// The master seed: the first 8 bytes of SHA-256 of
    /// `coanalysis-fusion-1|<commit of the rules>|<code>`. Made-up data has one that never
    /// changes.
    #[must_use]
    pub fn master(&self) -> u64 {
        match &self.rules_commit {
            Some(commit) => first_eight(&format!("{QUESTION}|{commit}|{}", self.code)),
            None => 20_261_231,
        }
    }

    /// The text of `fusion-freeze.json`.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("plain data") + "\n"
    }

    /// The digest of the log: SHA-256 of [`FusionFreeze::to_json`].
    #[must_use]
    pub fn digest(&self) -> String {
        hex(&Sha256::digest(self.to_json()))
    }
}

fn code_line(code: &str) -> String {
    format!("Code `{code}`, as in `fusion-freeze.json`. Nothing here comes from the corpus.")
}

fn seed_line(commit: &str) -> String {
    format!("Vault seeds from commit `{commit}`, the last that changed the code.")
}

/// The master seed of made-up vaults that nobody has seen before: the first 8 bytes of
/// SHA-256 of `coanalysis-fusion-1 vaults|<commit>`, with the last commit that changed
/// the code.
#[must_use]
pub fn fresh_seed(commit: &str) -> u64 {
    first_eight(&format!("{QUESTION} vaults|{commit}"))
}

fn first_eight(text: &str) -> u64 {
    let digest = Sha256::digest(text);
    u64::from_be_bytes(digest[..8].try_into().expect("eight of 32 bytes"))
}

/// The text of the table of synthetic tests. `commit` is what [`fresh_seed`] was made
/// of; a table without it, on the vaults of the tests, counts for nothing.
#[must_use]
pub fn table_text(code: &str, commit: Option<&str>, table: &str) -> String {
    let seeds = commit.map_or_else(
        || "Vault seeds of the tests: this table does not count.".to_owned(),
        seed_line,
    );
    format!(
        "# Synthetic tests of `PROTOCOL-FUSION.md` section 6\n\n**{HEADLINE}**\n\n{}\n{seeds}\n\n{table}",
        code_line(code)
    )
}

/// Check that a table is of this code, on vaults with the seed of `commit`, and that
/// every row passed at full size.
///
/// # Errors
/// [`FreezeError::Tests`].
pub fn check_table(text: &str, code: &str, commit: &str) -> Result<(), FreezeError> {
    let has = |wanted: String| text.lines().any(|line| line == wanted);
    if !has(code_line(code)) {
        return Err(FreezeError::Tests("they are not of this code".into()));
    }
    if !has(seed_line(commit)) {
        let why = "their vaults have not the seed of the last commit of the code";
        return Err(FreezeError::Tests(why.into()));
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
    fn a_draft_is_not_fixed() {
        for no in [
            "",
            "Status: DRAFT, not registered",
            "text Status: RULES FIXED 1 January 2027",
            "Status: DRAFT\nStatus: RULES FIXED 1 January 2027",
        ] {
            assert!(are_fixed(no).is_err(), "{no}");
        }
        assert!(are_fixed("# Rules\n\nStatus: RULES FIXED 1 January 2027\n").is_ok());
    }

    /// If a name must change, the code and the rules change together.
    #[test]
    fn the_rules_name_the_question_the_branch_and_the_log() {
        let rules = crates_dir().join("coanalysis/PROTOCOL-FUSION.md");
        let rules = std::fs::read_to_string(rules).unwrap();
        let log = REGISTRATION.log.trim_start_matches("crates/coanalysis/");
        for name in [QUESTION, REGISTRATION.branch, log] {
            assert!(rules.contains(name), "{name}");
        }
        let status = rules.lines().filter(|line| line.starts_with(STATUS));
        assert_eq!(status.count(), 1);
    }

    #[test]
    fn a_table_must_be_whole_and_of_this_code() {
        let line = |row: Row| format!("| {} | {} | x | yes |\n", row.name(), row.pages());
        let whole: String = Row::ALL.map(line).concat();
        let text = table_text("code", Some("commit"), &whole);
        let check = |text: &str| check_table(text, "code", "commit");
        check(&text).unwrap();
        assert!(check_table(&text, "other", "commit").is_err());
        assert!(check_table(&text, "code", "other").is_err());
        assert!(check(&table_text("code", None, &whole)).is_err());
        assert!(check(&text.replacen("| yes |", "| **no** |", 1)).is_err());
        assert!(check(&text.replacen("9900", "2000", 1)).is_err());
        assert!(check("").is_err());
        assert_ne!(fresh_seed("a"), fresh_seed("b"));
    }
}
