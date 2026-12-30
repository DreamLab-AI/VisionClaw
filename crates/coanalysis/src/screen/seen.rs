//! The pairs that no arm may hold because they were scored, tried or shown before
//! (`PROTOCOL-MODEL-SCREEN.md` section 3).
//!
//! The list is made from the private output of the recovery test, before the rules are
//! pushed, and the rules carry its salted digest. So nobody can choose it once the seed
//! is known, and the digest gives no pair away: without the salt, which stays private,
//! every pair of two public pages could be tried against it in a minute.

use std::path::{Path, PathBuf};

use rand::rngs::OsRng;
use rand::RngCore;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::flow::{outside, read};
use super::Error;
use crate::hex;
use crate::run::QUESTION as RECOVERY;

/// The files of the recovery test's private output that hold the pairs it scored
/// (`items.jsonl`, linked and unlinked) and the links that it drew and found no
/// counterpart for (`unmatched.jsonl`).
const FILES: [&str; 2] = ["items.jsonl", "unmatched.jsonl"];

/// What the line of the rules with the digest begins with.
pub const MARKED: &str = "Seen-pairs digest: ";

/// The list with its salt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pairs: Vec<[String; 2]>,
    salt: [u8; 32],
}

/// Each pair once, the smaller id first, in order.
fn in_order(pairs: impl IntoIterator<Item = [String; 2]>) -> Result<Vec<[String; 2]>, Error> {
    let mut pairs: Vec<[String; 2]> = pairs
        .into_iter()
        .map(|[p, q]| if p <= q { [p, q] } else { [q, p] })
        .collect();
    if pairs.iter().any(|[p, q]| p == q || p.is_empty()) {
        return Err(Error::Input("a pair seen before does not name two pages"));
    }
    pairs.sort_unstable();
    pairs.dedup();
    Ok(pairs)
}

fn pairs_of(text: &str) -> Result<Vec<[String; 2]>, Error> {
    let bad = |_| Error::Input("a line of the pairs seen before is not a list of two page ids");
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str(line).map_err(bad))
        .collect()
}

fn salt_file(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".salt");
    name.into()
}

impl Seen {
    /// A list with a given salt, for made-up data.
    ///
    /// # Errors
    /// [`Error::Input`] if a pair names one page twice.
    pub fn new(
        pairs: impl IntoIterator<Item = [String; 2]>,
        salt: [u8; 32],
    ) -> Result<Self, Error> {
        Ok(Self {
            pairs: in_order(pairs)?,
            salt,
        })
    }

    /// No pairs, for made-up data.
    #[must_use]
    pub fn none() -> Self {
        Self {
            pairs: Vec::new(),
            salt: [0; 32],
        }
    }

    /// Every pair that the recovery test scored or tried, from its private folder
    /// (the one given to `coanalysis run --private`), with the pairs of `extra`, a file
    /// with a JSON list of two page ids on each line. The salt is random.
    ///
    /// `report` is the run's published `report.json`: the private files must have the
    /// digests that it gives, so that none can be shortened.
    ///
    /// # Errors
    /// [`Error::Input`] or [`Error::Io`].
    pub fn of_the_recovery(
        private: &Path,
        report: &str,
        extra: Option<&Path>,
    ) -> Result<Self, Error> {
        #[derive(Deserialize)]
        struct Published {
            private_files: std::collections::BTreeMap<String, String>,
        }
        let published: Published = serde_json::from_str(report)
            .map_err(|_| Error::Input("the report of the recovery test cannot be read"))?;
        let mut pairs = Vec::new();
        for name in FILES {
            let text = read(&private.join(RECOVERY).join("private").join(name))?;
            let digest = hex(&Sha256::digest(&text));
            if published.private_files.get(name) != Some(&digest) {
                return Err(Error::Input(
                    "a private file of the recovery test is not the one its report names",
                ));
            }
            for line in text.lines() {
                let pair = serde_json::from_str::<Value>(line).ok().and_then(|line| {
                    let ends = if name == FILES[0] {
                        [&line["ends"][0]["page"], &line["ends"][1]["page"]]
                    } else {
                        [&line["a"], &line["b"]]
                    };
                    let [p, q] = ends.map(|end| end.as_str().map(str::to_owned));
                    Some([p?, q?])
                });
                pairs.push(pair.ok_or(Error::Input(
                    "a line of the recovery test's private files names no pair",
                ))?);
            }
        }
        if let Some(extra) = extra {
            pairs.extend(pairs_of(&read(extra)?)?);
        }
        let mut salt = [0; 32];
        OsRng.fill_bytes(&mut salt);
        Self::new(pairs, salt)
    }

    /// Write the list to `path`, and its salt beside it to `path` with `.salt` added.
    /// Neither may exist: another salt would be another digest.
    ///
    /// # Errors
    /// [`Error::Refused`] if a file is there or the folder is in a git work tree, or
    /// [`Error::Io`].
    pub fn save(&self, path: &Path) -> Result<(), Error> {
        let folder = match path.parent() {
            Some(folder) if folder != Path::new("") => folder,
            _ => Path::new("."),
        };
        outside(folder, None)?;
        let salt = salt_file(path);
        if path.exists() || salt.exists() {
            return Err(Error::Refused("there is a list of seen pairs already"));
        }
        for (path, text) in [
            (&salt, hex(&self.salt) + "\n"),
            (&path.to_path_buf(), self.text()),
        ] {
            private_file(path, &text).map_err(|e| Error::Io(path.clone(), e))?;
        }
        Ok(())
    }

    /// Read back what [`Seen::save`] wrote.
    ///
    /// # Errors
    /// [`Error::Input`] or [`Error::Io`].
    pub fn load(path: &Path) -> Result<Self, Error> {
        let text = read(&salt_file(path))?;
        let text = text.trim();
        let mut salt = [0; 32];
        for (at, byte) in salt.iter_mut().enumerate() {
            *byte = text
                .get(2 * at..2 * at + 2)
                .and_then(|two| u8::from_str_radix(two, 16).ok())
                .ok_or(Error::Input("the salt of the seen pairs cannot be read"))?;
        }
        if hex(&salt) != text {
            return Err(Error::Input("the salt of the seen pairs cannot be read"));
        }
        Self::new(pairs_of(&read(path)?)?, salt)
    }

    /// The pairs, sorted.
    #[must_use]
    pub fn pairs(&self) -> &[[String; 2]] {
        &self.pairs
    }

    fn text(&self) -> String {
        let line = |pair| serde_json::to_string(pair).expect("two strings") + "\n";
        self.pairs.iter().map(line).collect()
    }

    /// SHA-256 over the 32 bytes of the salt and the sorted list.
    #[must_use]
    pub fn digest(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.salt);
        hasher.update(self.text());
        hex(&hasher.finalize())
    }

    /// Refuse this list unless the rules carry its digest in their one marked line.
    ///
    /// # Errors
    /// [`Error::Refused`].
    pub fn is_named_in(&self, rules: &str) -> Result<(), Error> {
        let mut lines = rules.lines().filter_map(|line| line.strip_prefix(MARKED));
        let (Some(line), None) = (lines.next(), lines.next()) else {
            return Err(Error::Refused(
                "the rules must have one line with the digest of the seen pairs",
            ));
        };
        let named = line.trim().trim_matches('`');
        if named.len() != 64 || !named.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::Refused(
                "the digest of the seen pairs is not filled in in the rules",
            ));
        }
        if named != self.digest() {
            return Err(Error::Refused(
                "the pairs seen before are not those that the rules name",
            ));
        }
        Ok(())
    }
}

fn private_file(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(p: &str, q: &str) -> [String; 2] {
        [p.to_owned(), q.to_owned()]
    }

    /// A private folder of a run with two scored pairs and one that was tried.
    fn made_up(dir: &Path) -> String {
        let folder = dir.join(RECOVERY).join("private");
        std::fs::create_dir_all(&folder).unwrap();
        let items = "{\"id\":0,\"ends\":[{\"page\":\"b\"},{\"page\":\"a\"}]}\n\
                     {\"id\":1,\"ends\":[{\"page\":\"c\"},{\"page\":\"d\"}]}\n";
        let unmatched = "{\"a\":\"e\",\"b\":\"f\",\"rejections\":{}}\n";
        let mut digests = serde_json::Map::new();
        for (name, text) in FILES.iter().zip([items, unmatched]) {
            std::fs::write(folder.join(name), text).unwrap();
            digests.insert((*name).to_owned(), hex(&Sha256::digest(text)).into());
        }
        serde_json::json!({ "private_files": digests }).to_string()
    }

    #[test]
    fn the_list_is_what_the_run_scored_or_tried_and_the_extra_pairs() {
        let dir = tempfile::tempdir().unwrap();
        let report = made_up(dir.path());
        let extra = dir.path().join("extra");
        std::fs::write(&extra, "[\"z\",\"y\"]\n\n[\"a\",\"b\"]\n").unwrap();
        let seen = Seen::of_the_recovery(dir.path(), &report, Some(&extra)).unwrap();
        let all = [
            pair("a", "b"),
            pair("c", "d"),
            pair("e", "f"),
            pair("y", "z"),
        ];
        assert_eq!(seen.pairs(), all);
        // The same pairs each time, under another salt.
        let again = Seen::of_the_recovery(dir.path(), &report, Some(&extra)).unwrap();
        assert_eq!(seen.pairs(), again.pairs());
        assert_ne!(seen.digest(), again.digest());

        let path = dir.path().join("seen.jsonl");
        seen.save(&path).unwrap();
        assert_eq!(Seen::load(&path).unwrap(), seen);
        assert!(again.save(&path).is_err(), "never written over");

        // A private file with a line less is not the one that was published.
        let items = dir.path().join(RECOVERY).join("private/items.jsonl");
        std::fs::write(&items, "").unwrap();
        assert!(Seen::of_the_recovery(dir.path(), &report, None).is_err());
    }

    /// The list must be fixed before the seed is known, so the rules name it.
    #[test]
    fn only_the_list_that_the_rules_name_is_taken() {
        let seen = Seen::new([pair("a", "b"), pair("d", "c")], [7; 32]).unwrap();
        let rules = |digest: &str| format!("text\n{MARKED}`{digest}`\ntext\n");
        assert!(seen.is_named_in(&rules(&seen.digest())).is_ok());
        let fewer = Seen::new([pair("a", "b")], [7; 32]).unwrap();
        let why = |seen: &Seen, rules: &str| seen.is_named_in(rules).unwrap_err().to_string();
        assert!(why(&fewer, &rules(&seen.digest())).contains("not those"));
        let salted = Seen::new([pair("a", "b"), pair("c", "d")], [8; 32]).unwrap();
        assert!(why(&salted, &rules(&seen.digest())).contains("not those"));
        assert!(why(&seen, &rules("to be filled in")).contains("not filled in"));
        assert!(why(&seen, "no line").contains("one line"));
        assert!(why(&seen, &rules(&seen.digest()).repeat(2)).contains("one line"));
    }

    #[test]
    fn one_page_is_no_pair() {
        assert!(Seen::new([pair("a", "a")], [0; 32]).is_err());
    }
}
