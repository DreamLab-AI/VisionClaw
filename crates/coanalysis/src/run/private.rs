//! The private output (`PROTOCOL.md` section 15): everything per item, pair,
//! chain and file. It names pages and must never enter the repository.

use std::fmt::Write as _;

use rayon::prelude::*;
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::{Drawn, Error, Subject};
use crate::corpus::PageIx;
use crate::eligible::Key;
use crate::footing::{Ranked, METHODS};
use crate::hex;
use crate::leaks::Leaks;
use crate::linksonly::ChainTrace;
use crate::matching::Item;
use crate::scores::Scores;
use crate::scores::NAMES;
use crate::stats::Score;
use crate::view::Level;

/// The private files by name, with their text.
pub(super) struct Files(Vec<(&'static str, String)>);

/// One JSON value per line.
fn lines<T: Serialize>(values: impl IntoIterator<Item = T>) -> String {
    let mut text = String::new();
    for value in values {
        text.push_str(&serde_json::to_string(&value).expect("plain data"));
        text.push('\n');
    }
    text
}

/// The rank of each score, 1 for the highest; tied scores share the best rank.
fn ranks(scores: &[Score]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..scores.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(scores[i]));
    let mut ranks = vec![0; scores.len()];
    for (place, &i) in order.iter().enumerate() {
        let tied = place > 0 && scores[order[place - 1]] == scores[i];
        ranks[i] = if tied {
            ranks[order[place - 1]]
        } else {
            place + 1
        };
    }
    ranks
}

/// `path,SHA-256` of every input file of the snapshot, sorted by path.
fn manifest(subject: &Subject) -> Result<String, Error> {
    let mut rows = Vec::new();
    for name in [
        "ontology/collision-allowlist.yaml",
        "ontology/collision-decisions.yaml",
        "ontology/vocabulary.yaml",
    ] {
        let path = subject.root.join(name);
        let bytes = std::fs::read(&path).map_err(|e| Error::Io(path, e))?;
        rows.push((name.to_owned(), hex(&Sha256::digest(bytes))));
    }
    rows.extend(subject.snapshot.vault.pages.iter().map(|page| {
        let path = format!("knowledge/{}", page.rel_path.to_string_lossy());
        (path, hex(&Sha256::digest(page.source.as_bytes())))
    }));
    rows.sort();
    Ok(rows
        .into_iter()
        .fold(String::new(), |mut text, (path, sha)| {
            let _ = writeln!(text, "{sha}  {path}");
            text
        }))
}

/// The files that `PROTOCOL-debian.md` section 7 publishes: scores by package name and
/// no text. They are made in every run, but published only for the registered
/// collection, whose names are public.
pub(super) const BY_NAME: [&str; 2] = ["scores-by-package.csv", "prerequisites-by-package.csv"];

/// One line per item: its pages and, at L3, its score by each method.
fn scores_by_name(drawn: &Drawn<'_>, scores: &Scores) -> String {
    let id = |page: PageIx| drawn.ground.corpus().pages[page].id.as_str();
    let mut text = format!("a,b,linked,{}\n", NAMES.join(","));
    for (item, found) in drawn.matching.items.iter().zip(scores.at(Level::L3)) {
        let _ = write!(text, "{},{},{}", id(item.a), id(item.b), item.linked);
        for score in found {
            let _ = write!(text, ",{}", score.value());
        }
        text.push('\n');
    }
    text
}

/// One line per case and restriction: the rank from 0 of the hidden page.
fn ranks_by_name(drawn: &Drawn<'_>, ranked: &[Ranked]) -> String {
    let id = |page: PageIx| drawn.ground.corpus().pages[page].id.as_str();
    let mut text = format!("page,hidden,left_out,{}\n", METHODS.join(","));
    let restrictions = ["nothing", "1", "2", "3", "nothing; fewer candidates"];
    for r in ranked {
        for (what, [a, b, c, d]) in restrictions.iter().zip(r.ranks) {
            let (page, hidden) = (id(r.case.0), id(r.case.1));
            let _ = writeln!(text, "{page},{hidden},{what},{a},{b},{c},{d}");
        }
    }
    text
}

impl Files {
    pub(super) fn iter(&self) -> impl Iterator<Item = (&'static str, &str)> {
        self.0.iter().map(|(name, text)| (*name, text.as_str()))
    }

    /// Collect the files. A run that stopped at the checks has no scores.
    pub(super) fn new(
        subject: &Subject,
        drawn: &Drawn<'_>,
        leaks: Option<&Leaks>,
        scored: Option<(&Scores, &[ChainTrace], &[Ranked])>,
    ) -> Result<Self, Error> {
        let corpus = &subject.snapshot.corpus;
        let id = |page: PageIx| corpus.pages[page].id.as_str();
        let excluded = drawn.eligible.excluded.iter().map(
            |((a, b), reason)| json!({"a": id(*a), "b": id(*b), "reason": format!("{reason:?}")}),
        );
        let unmatched = drawn.matching.unmatched.iter().map(|u| {
            let rejections: serde_json::Map<String, Value> = u
                .rejections
                .iter()
                .map(|(reason, count)| (format!("{reason:?}"), json!(count)))
                .collect();
            json!({"a": id(u.pages.0), "b": id(u.pages.1), "rejections": rejections})
        });
        let reserved = drawn.matching.reserved.iter();
        let reserved = reserved.map(|&(a, b)| json!({"a": id(a), "b": id(b)}));
        let mut files = vec![
            ("items.jsonl", items(drawn, leaks)),
            ("excluded.jsonl", lines(excluded)),
            ("unmatched.jsonl", lines(unmatched)),
            ("reserved.jsonl", lines(reserved)),
            ("manifest.txt", manifest(subject)?),
        ];
        if let Some((scores, traces, ranked)) = scored {
            files.push(("scores.csv", score_table(scores)));
            files.push(("chains.jsonl", lines(traces)));
            let rows = ranked
                .iter()
                .map(|r| json!({"page": id(r.case.0), "hidden": id(r.case.1), "ranks": r.ranks}));
            files.push(("prerequisites.jsonl", lines(rows)));
            files.push((BY_NAME[0], scores_by_name(drawn, scores)));
            files.push((BY_NAME[1], ranks_by_name(drawn, ranked)));
        }
        Ok(Self(files))
    }
}

/// One line per item: what it is, what was removed, and what the gap classifier
/// predicted.
fn items(drawn: &Drawn<'_>, leaks: Option<&Leaks>) -> String {
    let fit = leaks.and_then(|l| l.gap.as_ref().ok()).map(|r| &r.fit);
    let corpus = drawn.ground.corpus();
    let relation = |r: usize| corpus.relations[r].key.as_str();
    let end = |item: &Item, end: usize| {
        let page = item.pages()[end];
        let other = item.pages()[1 - end];
        let record = &corpus.pages[page];
        let removal = &item.removals[end];
        let keys: Vec<&str> = removal
            .keys
            .iter()
            .map(|key| match key {
                Key::Relation(r) => relation(*r),
                Key::Links => "links",
            })
            .collect();
        json!({
            "page": record.id,
            "partner": corpus.pages[removal.hidden].id,
            "degree": drawn.ground.graph().degree(page),
            "domain": record.domain,
            "tool": record.tool.as_ref().map(|t| &t.via),
            "keys_removed": keys,
            "blocks_removed": removal.blocks,
            "units_removed": removal.units,
            "tokens_removed": drawn.gap_texts.tokens_in(page, &removal.units),
            "units_naming_other": drawn.ground.texts().page(page).naming(other).len(),
        })
    };
    let rows: Vec<Value> = drawn
        .matching
        .items
        .par_iter()
        .map(|item| {
            let pair = crate::eligible::page_pair(item.a, item.b);
            let at = corpus.pairs.binary_search_by_key(&pair, |p| (p.a, p.b));
            let relations: Vec<&str> = at.map_or_else(
                |_| Vec::new(),
                |at| {
                    let relations = corpus.pairs[at].relations.iter();
                    relations.map(|r| relation(r.relation)).collect()
                },
            );
            json!({
                "id": item.id,
                "linked": item.linked,
                "partner_item": item.partner_item,
                "draw": item.draw,
                "wide_rule": item.wide,
                "relations": relations,
                "ends": [end(item, 0), end(item, 1)],
                "gap_prediction": fit.and_then(|f| f.predictions[item.id]),
                "gap_fold": fit.map(|f| f.fold[item.id]),
            })
        })
        .collect();
    lines(rows)
}

/// `item,level,method,score,rank` for every method and level.
fn score_table(scores: &Scores) -> String {
    let mut text = String::from("item,level,method,score,rank\n");
    for (level, found) in scores.levels.iter().enumerate() {
        for (m, name) in NAMES.iter().enumerate() {
            let column: Vec<Score> = found.iter().map(|s| s[m]).collect();
            for (item, (score, rank)) in column.iter().zip(ranks(&column)).enumerate() {
                let _ = writeln!(text, "{item},L{level},{name},{},{rank}", score.value());
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tied_scores_share_the_best_rank() {
        let scores = [2.0, 5.0, 2.0, 1.0].map(|x| Score::round(x).unwrap());
        assert_eq!(ranks(&scores), [2, 1, 2, 4]);
    }
}
