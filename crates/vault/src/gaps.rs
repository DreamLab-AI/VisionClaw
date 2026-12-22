//! `vault gaps`: where the corpus is thin. Three lists, read from the vault and written nowhere:
//!
//! * **unsourced**: pages other pages link to that name no source, most linked first;
//! * **orphaned**: pages no other page links to;
//! * **overdue**: pages past their `stale_after` date, longest overdue first.
//!
//! The lists say what to look at, not what to do: a person decides. Links are counted within one
//! vault, one per linking page; a page's link to itself does not count.
//!
//! Each list is split into public pages, which are named, and private ones, which are only
//! counted ([`Listed`]): a private page's name can say as much as its text. The caller sees the
//! private names only by asking [`Listed::private`].

use time::format_description::well_known::Rfc3339;
use time::macros::format_description;
use time::{Date, OffsetDateTime};
use vault_core::graph::VaultGraph;
use vault_core::page::Vault;
use vault_core::vocabulary::Vocabulary;

/// One page in a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gap {
    /// The page's path in the repository, e.g. `knowledge/ETSI/Domain.md`.
    pub path: String,
    /// How many other pages link to it.
    pub links: usize,
    /// Its `stale_after`, as written.
    pub stale_after: Option<String>,
}

/// One list, with the private pages kept apart. Both halves are in rank order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listed {
    /// Pages that are public under the vault's rules.
    pub public: Vec<Gap>,
    /// Every other page. Count these; name them only when the operator asks.
    pub private: Vec<Gap>,
}

/// What [`find`] found in one vault.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Gaps {
    /// Pages examined.
    pub pages: usize,
    /// Linked to, and naming no source. Most linked first, then by path.
    pub unsourced: Listed,
    /// Linked to by nothing. By path.
    pub orphaned: Listed,
    /// Past `stale_after`. Longest overdue first, then by path.
    pub overdue: Listed,
    /// Pages whose `stale_after` is not a date, so nobody can say whether they are overdue. By
    /// path.
    pub unreadable_date: Listed,
}

/// Find the gaps in `vault` as of `now`. The same vault and time give the same lists.
#[must_use]
pub fn find(vault: &Vault, vocab: &Vocabulary, now: OffsetDateTime) -> Gaps {
    let graph = VaultGraph::build(vault, vocab);
    let rules = vault.rules(Some(vocab.version));
    let mut gaps = Gaps {
        pages: vault.pages.len(),
        ..Gaps::default()
    };
    let mut overdue = Vec::new();
    for page in &vault.pages {
        let okf = page.okf();
        let linking: std::collections::HashSet<&str> = graph
            .backlinks(&page.id)
            .iter()
            .map(|edge| edge.target.as_str())
            .filter(|from| *from != page.id)
            .collect();
        let gap = Gap {
            path: format!("{}/{}", vault.kind.dir_name(), page.rel_path.display()),
            links: linking.len(),
            stale_after: okf.stale_after.clone(),
        };
        let public = page.is_public(rules);
        if gap.links == 0 {
            gaps.orphaned.add(public, gap.clone());
        } else if okf.sources.is_empty() {
            gaps.unsourced.add(public, gap.clone());
        }
        if let Some(text) = &okf.stale_after {
            match review_date(text) {
                None => gaps.unreadable_date.add(public, gap),
                Some(due) if due < now => overdue.push((due, public, gap)),
                Some(_) => {}
            }
        }
    }
    overdue.sort_by(|a, b| (a.0, &a.2.path).cmp(&(b.0, &b.2.path)));
    for (_, public, gap) in overdue {
        gaps.overdue.add(public, gap);
    }
    for half in [&mut gaps.unsourced.public, &mut gaps.unsourced.private] {
        half.sort_by(|a, b| b.links.cmp(&a.links).then_with(|| a.path.cmp(&b.path)));
    }
    for list in [&mut gaps.orphaned, &mut gaps.unreadable_date] {
        list.public.sort_by(|a, b| a.path.cmp(&b.path));
        list.private.sort_by(|a, b| a.path.cmp(&b.path));
    }
    gaps
}

impl Listed {
    fn add(&mut self, public: bool, gap: Gap) {
        if public {
            self.public.push(gap);
        } else {
            self.private.push(gap);
        }
    }
}

/// `stale_after` as an instant: RFC 3339, or a bare date read as midnight UTC at its start.
fn review_date(text: &str) -> Option<OffsetDateTime> {
    let text = text.trim();
    OffsetDateTime::parse(text, &Rfc3339).ok().or_else(|| {
        Date::parse(text, format_description!("[year]-[month]-[day]"))
            .ok()
            .map(|day| day.midnight().assume_utc())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;
    use vault_core::page::{Page, VaultKind};

    const NOW: OffsetDateTime = datetime!(2026-12-21 12:00 UTC);

    fn page(id: &str, header: &str, body: &str) -> Page {
        let text = format!("---\ntype: Class\n{header}---\n{body}\n");
        let file = format!("{id}.md");
        Page::parse(file.clone(), file, id, &text).unwrap()
    }

    fn gaps(pages: Vec<Page>) -> Gaps {
        let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/fixture");
        let (_, vocab) = Vocabulary::discover(&repo).unwrap();
        let vault = Vault {
            root: std::path::PathBuf::new(),
            kind: VaultKind::Knowledge,
            pages,
            journals: Vec::new(),
            skipped: Vec::new(),
        };
        find(&vault, &vocab, NOW)
    }

    fn paths(list: &[Gap]) -> Vec<&str> {
        list.iter().map(|g| g.path.as_str()).collect()
    }

    const SOURCED: &str =
        "public: true\nsources:\n- id: paper\n  resource: https://example.org/p\n";

    #[test]
    fn unsourced_pages_rank_by_how_many_pages_lean_on_them() {
        let g = gaps(vec![
            page("Once", "public: true\n", ""),
            page("Twice", "public: true\n", "[[Twice]]"),
            page("Sourced", SOURCED, ""),
            page("A", SOURCED, "[[Twice]] and again [[Twice]], [[Sourced]]"),
            page("B", SOURCED, "[[Twice]] [[Once]]"),
        ]);
        assert_eq!(
            paths(&g.unsourced.public),
            ["knowledge/Twice.md", "knowledge/Once.md"]
        );
        assert_eq!(g.unsourced.public[0].links, 2, "one per page, never itself");
        assert_eq!(
            paths(&g.orphaned.public),
            ["knowledge/A.md", "knowledge/B.md"]
        );
    }

    #[test]
    fn overdue_is_past_the_date_and_an_unreadable_date_is_said_so() {
        let due = |date: &str| format!("public: true\nstale_after: \"{date}\"\n");
        let g = gaps(vec![
            page("Late", &due("2026-12-20T00:00:00Z"), ""),
            page("Later", &due("2025-01-01"), ""),
            page("Fine", &due("2027-01-01T00:00:00Z"), ""),
            page("Typo", &due("next spring"), ""),
            page("Undated", "public: true\n", ""),
        ]);
        assert_eq!(
            paths(&g.overdue.public),
            ["knowledge/Later.md", "knowledge/Late.md"]
        );
        assert_eq!(paths(&g.unreadable_date.public), ["knowledge/Typo.md"]);
    }

    #[test]
    fn a_page_that_is_not_public_is_only_ever_in_the_private_half() {
        let g = gaps(vec![
            page("Secret", "stale_after: \"2020-01-01\"\n", ""),
            page("Diary", "public: false\n", ""),
            page("Open", "public: true\n", "[[Diary]]"),
        ]);
        assert_eq!(paths(&g.orphaned.public), ["knowledge/Open.md"]);
        assert_eq!(paths(&g.orphaned.private), ["knowledge/Secret.md"]);
        assert_eq!(paths(&g.unsourced.private), ["knowledge/Diary.md"]);
        assert_eq!(paths(&g.overdue.private), ["knowledge/Secret.md"]);
        assert!(g.unsourced.public.is_empty() && g.overdue.public.is_empty());
    }
}
