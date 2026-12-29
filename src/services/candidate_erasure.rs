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

/// The names that no public page has after a sync, and a page that is held back has: one this sync
/// judged so, or one on the record of unpublished pages from before.
///
/// A row of the record does not count if this sync found its file public, if the file could never
/// be read (nobody judged it), or if the file is gone (then the listing decides).
///
/// A name that a public page has too stays out, whatever private note shares it: the verdicts are
/// about a name that everybody may see. [`CandidateSight`] hides the candidate while the note is
/// there. `recorded` is the marker of each file from before this sync, empty for one that was not
/// read. A file with a marker that is neither held back nor `vanished` was public when it was last
/// read.
///
/// So does a page whose frontmatter cannot be read: a typing error hides it, and only somebody who
/// says that it is private erases what was said about it.
///
/// [`CandidateSight`]: crate::services::candidate_sight::CandidateSight
#[must_use]
pub fn names_held_back(
    judged: &Judged,
    record: &[Withheld],
    recorded: &HashMap<String, String>,
    vanished: &[String],
    base_paths: &[String],
) -> BTreeSet<String> {
    let on_record = || {
        let rows = record.iter().filter(|row| !row.gone);
        rows.filter(|row| !matches!(judged.get(&row.page.path), Some(None)))
    };
    let not_public: BTreeSet<&str> = on_record()
        .map(|row| row.page.path.as_str())
        .chain(vanished.iter().map(String::as_str))
        .collect();
    let public_now = judged.iter().filter(|(_, held)| held.is_none());
    let public_before = recorded
        .iter()
        .filter(|(path, marker)| !marker.is_empty() && !judged.contains_key(*path))
        .filter(|(path, _)| !not_public.contains(path.as_str()));
    let public: BTreeSet<String> = public_now
        .map(|(path, _)| path)
        .chain(public_before.map(|(path, _)| path))
        .filter_map(|path| page_name_from_repo_path(path, base_paths))
        .collect();
    let before = on_record().filter(|row| !row.unread).map(|row| &row.page);
    let held_back = judged.values().flatten().chain(before);
    held_back
        .filter(|page| !page.unclear)
        .filter_map(|page| page.identity.clone())
        .filter(|name| !public.contains(name))
        .collect()
}

/// The names of the pages the corpus has. `listed` is a **complete** listing in which every base
/// path has a page: one without may just not be mounted, and nobody can say what it has.
#[must_use]
pub fn names_still_there<'a>(
    listed: impl IntoIterator<Item = &'a str>,
    base_paths: &[String],
) -> BTreeSet<String> {
    let listed = listed.into_iter();
    listed
        .filter_map(|path| page_name_from_repo_path(path, base_paths))
        .collect()
}

/// Delete every candidate that names a page in `held_back` or, if `still_there` is given, a page
/// that is not in it. Pass `None` unless [`names_still_there`] can tell. Without a store there is nothing to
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
        let held = names_held_back(&judged, &record, &HashMap::new(), &[], &bases());
        assert_eq!(held, names(&["Before", "Now"]));
    }

    #[test]
    fn a_name_that_a_public_page_has_too_is_not_held_back() {
        let twin = |path: &str| by_path(path, &bases());
        let judged = Judged::from([
            ("working/A.md".into(), Some(twin("working/A.md"))),
            ("knowledge/B.md".into(), None),
            ("working/C.md".into(), Some(twin("working/C.md"))),
            ("working/D.md".into(), Some(twin("working/D.md"))),
            ("working/E.md".into(), Some(twin("working/E.md"))),
        ]);
        let row = |path: &str| Withheld {
            page: twin(path),
            unread: false,
            gone: false,
        };
        let record = [row("working/B.md"), row("knowledge/C.md")];
        let recorded: HashMap<String, String> = [
            ("knowledge/A.md", "read"),
            ("knowledge/C.md", "read"),
            ("knowledge/D.md", ""),
            ("knowledge/E.md", "read"),
        ]
        .map(|(path, marker)| (path.to_string(), marker.to_string()))
        .into();
        let vanished = ["knowledge/E.md".to_string()];
        let held = names_held_back(&judged, &record, &recorded, &vanished, &bases());
        // C is private twice, D was never read, and the public E is gone.
        assert_eq!(held, names(&["C", "D", "E"]));
    }

    #[test]
    fn what_is_still_there_goes_by_page_names() {
        let listed = ["knowledge/A___B.md", "working/New.md", "elsewhere/C.md"];
        assert_eq!(names_still_there(listed, &bases()), names(&["A/B", "New"]));
    }

    #[tokio::test]
    async fn without_a_store_nothing_happens() {
        let done = erase_after_sync(None, names(&["A"]), Some(names(&["B"]))).await;
        assert!(done.is_ok());
    }
}
