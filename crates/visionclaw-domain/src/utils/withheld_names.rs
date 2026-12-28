//! The names of the pages that the corpus has and the graph does not: the sync read them and did
//! not publish them, so nothing else in the server knows that they exist. The visibility filter
//! needs their names to tell a link to a private note from a link to a page nobody wrote yet.
//!
//! The set is built once, when a sync changes the record, and shared by every view. It is never
//! sent to anyone.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use serde::{Deserialize, Serialize};

use super::visibility_filter::Names;

/// One page that was not published.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WithheldPage {
    /// Its path in the corpus repository.
    pub path: String,
    /// Its identity, title, aliases and IRIs, as far as the page could be read.
    pub identity: Option<String>,
    pub title: Option<String>,
    pub aliases: Vec<String>,
    pub iris: Vec<String>,
    /// Its frontmatter cannot be read, so nobody has said that it is private. It is withheld all
    /// the same.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unclear: bool,
}

/// The names of all withheld pages.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WithheldNames {
    pub(super) names: Names,
    /// Link targets by the slug that a class IRI was made of.
    written: HashMap<String, Vec<String>>,
    complete: bool,
}

impl WithheldNames {
    /// Nothing is known: every link that leads to no visible page may lead to a withheld one.
    pub fn unknown() -> Self {
        Self::default()
    }

    /// `pages` are all there are.
    pub fn complete<'a>(pages: impl IntoIterator<Item = &'a WithheldPage>) -> Self {
        Self {
            complete: true,
            ..Self::incomplete(pages)
        }
    }

    /// There may be more than `pages`.
    pub fn incomplete<'a>(pages: impl IntoIterator<Item = &'a WithheldPage>) -> Self {
        let mut names = Names::default();
        for page in pages {
            names.add_path(&page.path);
            if let Some(identity) = &page.identity {
                names.add_path(identity);
            }
            page.title.iter().for_each(|title| names.add(title));
            page.iris.iter().for_each(|iri| names.add(iri));
            page.aliases.iter().for_each(|alias| names.add_short(alias));
        }
        Self {
            names,
            ..Self::default()
        }
    }

    /// With the link targets that class IRIs in the store were made of. The slug of `TCP/IP` does
    /// not tell that the link may lead to `IP`, so an IRI goes where the link would.
    pub fn with_written(mut self, targets: impl IntoIterator<Item = String>) -> Self {
        for target in targets {
            let slug = vault_core::slug::slugify(&target);
            self.written.entry(slug).or_default().push(target);
        }
        self
    }

    pub(super) fn written_as(&self, slug: &str) -> &[String] {
        self.written.get(slug).map_or(&[], Vec::as_slice)
    }

    /// Whether a name that is not here is no withheld page's.
    pub fn is_complete(&self) -> bool {
        self.complete
    }

    /// Whether there is nothing to hide.
    pub(super) fn is_empty(&self) -> bool {
        self.complete && self.names.is_empty()
    }
}

/// The names of now, and with them those of deleted pages.
type Current = RwLock<(Arc<WithheldNames>, Arc<WithheldNames>)>;

fn current() -> &'static Current {
    static CURRENT: OnceLock<Current> = OnceLock::new();
    CURRENT.get_or_init(Default::default)
}

/// The names every view of this process goes by. [`WithheldNames::unknown`] until
/// [`set_withheld_names`] is called.
pub fn withheld_names() -> Arc<WithheldNames> {
    let current = current().read().unwrap_or_else(|e| e.into_inner());
    Arc::clone(&current.0)
}

/// [`withheld_names`] and the names of the withheld pages that were deleted since, for files that
/// were written while they existed.
pub fn withheld_names_ever() -> Arc<WithheldNames> {
    let current = current().read().unwrap_or_else(|e| e.into_inner());
    Arc::clone(&current.1)
}

/// Replace the names every view of this process goes by.
pub fn set_withheld_names(now: Arc<WithheldNames>, ever: Arc<WithheldNames>) {
    let mut current = current().write().unwrap_or_else(|e| e.into_inner());
    *current = (now, ever);
}

/// Nothing is known any more: only links to visible pages stay.
pub fn forget_withheld_names() {
    set_withheld_names(Arc::default(), Arc::default());
}
