//! What the end of a sync takes out of the co-analysis store (ADR-2280, point 9).
//!
//! Every candidate that names a page the corpus holds back goes, and, if the listing was complete,
//! every candidate that names a page the corpus no longer has. With it go its verdicts, passages,
//! findings and proposal reference.
//!
//! The decision does not go by what this sync happened to read alone. An ordinary sync reads
//! changed pages only, so a page that turned private before a backup was restored, or while
//! another program synced, would never be judged again. The record of unpublished pages has it.
//!
//! Nothing here logs, counts or returns what was deleted, or that anything was.

use std::collections::{BTreeSet, HashMap};

use visionclaw_domain::vault::page_name_from_repo_path;

use crate::adapters::sqlite_candidate_repository::{
    CandidateStoreError, SqliteCandidateRepository,
};
use crate::services::withheld_pages::{Judged, Withheld};

/// The names of the pages that are not public after a sync: those it judged so, and those on the
/// record of unpublished pages from before.
///
/// A row of the record does not count if this sync found its file public, if the file could never
/// be read (nobody judged it), or if the file is gone (then the listing decides).
#[must_use]
pub fn names_held_back(judged: &Judged, record: &[Withheld]) -> BTreeSet<String> {
    let now = judged.values().flatten();
    let before = record
        .iter()
        .filter(|row| !row.unread && !row.gone)
        .filter(|row| !matches!(judged.get(&row.page.path), Some(None)))
        .map(|row| &row.page);
    now.chain(before)
        .filter_map(|page| page.identity.clone())
        .collect()
}

/// The names of the pages the corpus has, after a **complete** listing: every file `listed`, and
/// the files an earlier sync `recorded` that are neither listed nor `vanished`. The latter lie
/// under a base path that lists nothing, which is taken as not mounted and not as emptied.
#[must_use]
pub fn names_still_there<'a>(
    listed: impl IntoIterator<Item = &'a str>,
    recorded: &'a HashMap<String, String>,
    vanished: &[String],
    base_paths: &[String],
) -> BTreeSet<String> {
    let vanished: BTreeSet<&str> = vanished.iter().map(String::as_str).collect();
    let not_mounted = recorded
        .keys()
        .map(String::as_str)
        .filter(|path| !vanished.contains(path));
    listed
        .into_iter()
        .chain(not_mounted)
        .filter_map(|path| page_name_from_repo_path(path, base_paths))
        .collect()
}

/// Delete every candidate that names a page in `held_back` or, if `still_there` is given, a page
/// that is not in it. Pass `None` after an incomplete listing. Without a store there is nothing to
/// do, and none is made.
///
/// # Errors
/// If the store could not finish. The next sync does all of it again; the error is the same
/// whether or not anything was to be deleted, and names no page.
pub async fn erase_after_sync(
    store: Option<&SqliteCandidateRepository>,
    held_back: BTreeSet<String>,
    still_there: Option<BTreeSet<String>>,
) -> Result<(), CandidateStoreError> {
    match store {
        Some(store) => store.erase_pages(held_back, still_there).await,
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::withheld_pages::by_path;

    fn bases() -> Vec<String> {
        vec!["knowledge".into(), "working".into()]
    }

    fn names(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn held_back_is_what_was_judged_now_or_before() {
        let row = |path: &str, unread, gone| Withheld {
            page: by_path(path, &bases()),
            unread,
            gone,
        };
        let judged = Judged::from([
            (
                "knowledge/Now.md".into(),
                Some(by_path("knowledge/Now.md", &bases())),
            ),
            ("knowledge/Published.md".into(), None),
        ]);
        let record = [
            row("knowledge/Before.md", false, false),
            row("knowledge/Published.md", false, false),
            row("knowledge/Never read.md", true, false),
            row("knowledge/Gone.md", false, true),
            row("knowledge/templates/No page.md", false, false),
        ];
        assert_eq!(names_held_back(&judged, &record), names(&["Before", "Now"]));
    }

    #[test]
    fn a_base_path_that_is_not_mounted_keeps_its_pages() {
        let recorded: HashMap<String, String> = [
            "knowledge/A___B.md",
            "knowledge/Deleted.md",
            "working/Away.md",
        ]
        .map(|p| (p.to_string(), "marker".to_string()))
        .into();
        let there = names_still_there(
            ["knowledge/A___B.md", "knowledge/New.md"],
            &recorded,
            &["knowledge/Deleted.md".to_string()],
            &bases(),
        );
        assert_eq!(there, names(&["A/B", "Away", "New"]));
    }

    #[tokio::test]
    async fn without_a_store_nothing_happens() {
        let done = erase_after_sync(None, names(&["A"]), Some(names(&["B"]))).await;
        assert!(done.is_ok());
    }
}
