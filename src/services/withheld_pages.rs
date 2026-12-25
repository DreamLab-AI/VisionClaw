//! The record of the pages that the corpus has and does not publish.
//!
//! The sync reads a private note, refuses it and stores nothing of it, so without this record
//! nobody could tell a link to it from a link to a page that nobody wrote yet. The record holds
//! names only: path, title, aliases, IRI. It stays in the server: the visibility filter reads it
//! ([`visionclaw_domain::utils::withheld_names`]), nothing sends it, and a log line may give its
//! size but not its names.
//!
//! A page is on the record from the sync that first refuses it until it becomes public. The names
//! of a deleted page are kept for the shares made while it existed.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use visionclaw_domain::utils::withheld_names::{
    forget_withheld_names, set_withheld_names, WithheldNames, WithheldPage,
};
use visionclaw_domain::vault::Rules;

use crate::adapters::sqlite_settings_repository::SqliteSettingsRepository;

/// What the sync found out about a page it read: its names, or `None` for a public page.
pub type Judged = HashMap<String, Option<WithheldPage>>;

/// How far the record goes. Stored with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// Every page that was listed has been judged, but the listing was cut short.
    Listed,
    /// Every page has been judged.
    All,
}

impl Reach {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Listed => "listed",
            Self::All => "all",
        }
    }

    pub fn parse(stored: &str) -> Option<Self> {
        [Self::Listed, Self::All]
            .into_iter()
            .find(|reach| reach.as_str() == stored)
    }
}

/// One row of the record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Withheld {
    pub page: WithheldPage,
    /// The page was never read, so only the names in its path are known.
    pub unread: bool,
    /// The corpus no longer has the page.
    pub gone: bool,
}

/// The names of the page at `path`, or `None` if it is public. `admitted` is whether the sync puts
/// it in the graph: a formal class that is not public is there, but a page of the same name can
/// stand in its place.
pub fn judge(
    path: &str,
    content: &str,
    rules: Rules,
    base_paths: &[String],
    admitted: bool,
) -> Option<WithheldPage> {
    let meta = visionclaw_domain::vault::parse(content, rules);
    if admitted && meta.public {
        return None;
    }
    let mut page = by_path(path, base_paths);
    page.iris.extend(meta.resource);
    page.iris.extend(meta.owl_class);
    // A class page without an IRI of its own has one from its name.
    if let Ok(Some(class)) = crate::services::page_parser::parse_page(content, path, base_paths) {
        let minted = class.entity.class_iri;
        page.iris
            .extend(minted.filter(|iri| !page.iris.contains(iri)));
    }
    page.title = meta.title;
    page.aliases = meta.aliases;
    if page.title.is_none() && page.aliases.is_empty() {
        page.aliases = names_in_broken_frontmatter(content);
    }
    Some(page)
}

/// What the path alone says about a page.
pub fn by_path(path: &str, base_paths: &[String]) -> WithheldPage {
    WithheldPage {
        path: path.to_string(),
        identity: visionclaw_domain::vault::page_name_from_repo_path(path, base_paths),
        ..WithheldPage::default()
    }
}

/// The values of `title` and `aliases` in frontmatter that is no valid YAML, line by line.
fn names_in_broken_frontmatter(content: &str) -> Vec<String> {
    let content = content.trim_start_matches('\u{feff}');
    let Some(block) = content.strip_prefix("---") else {
        return Vec::new();
    };
    let mut names = Vec::new();
    let mut within = false;
    for line in block
        .lines()
        .skip(1)
        .take_while(|line| line.trim() != "---")
    {
        let value = if let Some(item) = line.trim_start().strip_prefix("- ") {
            item
        } else if let Some((key, value)) = line.split_once(':') {
            within = matches!(key.trim(), "title" | "alias" | "aliases");
            value
        } else {
            continue;
        };
        if within {
            let bare = |c: char| c.is_whitespace() || "\"'[]".contains(c);
            let whole = value.trim_matches(bare);
            names.push(whole.to_string());
            names.extend(whole.split(',').map(|v| v.trim_matches(bare).to_string()));
        }
    }
    names.retain(|name| !name.is_empty());
    names.dedup();
    names
}

/// How many pages were never read. While there are any, nobody knows all names.
pub fn unread(record: &[Withheld]) -> usize {
    record.iter().filter(|row| row.unread && !row.gone).count()
}

/// The pages on the record that the corpus no longer has. `listed` is everything it has now. A
/// base path that lists nothing at all is not mounted, and its pages stay.
pub fn no_longer_there(
    record: &[Withheld],
    listed: &HashSet<&str>,
    base_paths: &[String],
) -> Vec<String> {
    let base_of = |path: &str| {
        base_paths.iter().position(|base| {
            let base = base.trim_matches('/');
            let rest = path.strip_prefix(base);
            base.is_empty() || rest.is_some_and(|rest| rest.starts_with('/'))
        })
    };
    let mounted: HashSet<Option<usize>> = listed.iter().map(|path| base_of(path)).collect();
    record
        .iter()
        .filter(|row| !row.gone && !listed.contains(row.page.path.as_str()))
        .map(|row| row.page.path.as_str())
        .filter(|path| base_of(path).is_none() || mounted.contains(&base_of(path)))
        .map(str::to_string)
        .collect()
}

/// Let every view of this process go by the stored record. If it cannot be read, does not reach
/// every page, or a sync has not finished it, only links to visible pages stay.
pub async fn install(db: &SqliteSettingsRepository) -> Result<(), String> {
    let read = async {
        let open = db.withheld_is_open().await?;
        let reach = db.withheld_reach().await?;
        Ok::<_, crate::ports::settings_repository::SettingsRepositoryError>((
            reach.filter(|_| !open),
            db.withheld_pages().await?,
        ))
    };
    let (reach, record) = match read.await {
        Ok(read) => read,
        Err(e) => {
            forget_withheld_names();
            return Err(format!("reading the record of unpublished pages: {e}"));
        }
    };
    let built = tokio::task::spawn_blocking(move || {
        let (gone, here): (Vec<_>, Vec<_>) = record.into_iter().partition(|row| row.gone);
        let unread = unread(&here);
        let complete = reach == Some(Reach::All) && unread == 0;
        log::info!(
            "Unpublished pages: {} on record, {unread} not read, {}",
            here.len(),
            if complete {
                "complete"
            } else {
                "not complete: links to pages nobody can see are left out"
            }
        );
        let names = |rows: &mut dyn Iterator<Item = &Withheld>| {
            let pages = rows.map(|row| &row.page);
            if complete {
                WithheldNames::complete(pages)
            } else {
                WithheldNames::incomplete(pages)
            }
        };
        let now = Arc::new(names(&mut here.iter()));
        let ever = if gone.is_empty() {
            Arc::clone(&now)
        } else {
            Arc::new(names(&mut here.iter().chain(&gone)))
        };
        set_withheld_names(now, ever);
    });
    built.await.map_err(|e| {
        forget_withheld_names();
        format!("building the names of unpublished pages: {e}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bases() -> Vec<String> {
        vec!["knowledge".into(), "working".into()]
    }

    fn read(content: &str, admitted: bool) -> Option<WithheldPage> {
        judge(
            "working/Diary/My Plan.md",
            content,
            Rules::PublicFlag,
            &bases(),
            admitted,
        )
    }

    #[test]
    fn a_page_is_withheld_unless_it_is_public_and_in_the_graph() {
        let public = "---\npublic: true\ntitle: T\n---\n";
        assert_eq!(read(public, true), None);
        assert!(read(public, false).is_some());
        let class = read("---\nowl-class: \"mv:Plan\"\naliases: [A, B]\n---\n", true).unwrap();
        assert_eq!(class.iris, ["mv:Plan"]);
        assert_eq!(class.aliases, ["A", "B"]);
        assert_eq!(class.identity.as_deref(), Some("Diary/My Plan"));
    }

    #[test]
    fn a_page_that_cannot_be_parsed_still_has_its_names() {
        let page = read(
            "---\ntitle: \"What: I want\ntags:\n  - work\naliases:\n  - Second, name\npublic: [true\n",
            false,
        )
        .unwrap();
        for name in ["What: I want", "Second, name", "Second", "name"] {
            assert!(page.aliases.iter().any(|a| a == name), "{name}: {page:?}");
        }
        assert!(!page.aliases.iter().any(|a| a == "work"));
        assert_eq!(page.path, "working/Diary/My Plan.md");
    }

    #[test]
    fn a_base_path_that_lists_nothing_keeps_its_pages() {
        let row = |path: &str| Withheld {
            page: by_path(path, &bases()),
            unread: false,
            gone: false,
        };
        let record = [
            row("knowledge/Gone.md"),
            row("knowledge/Here.md"),
            row("working/Unmounted.md"),
            row("notes/Outside.md"),
        ];
        let listed = HashSet::from(["knowledge/Here.md"]);
        assert_eq!(
            no_longer_there(&record, &listed, &bases()),
            ["knowledge/Gone.md", "notes/Outside.md"]
        );
    }
}
