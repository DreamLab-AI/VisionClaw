//! Which copies in the flat markdown mirror may still be read, and the removal
//! of the others (ADR-2040).
//!
//! `FileService` fills the mirror from GitHub once and does not follow the
//! corpus afterwards, so a copy says what a page was, not what it is. A copy
//! counts as current while the last sync recorded a page of that file name with
//! exactly the copy's text: GitHub's change marker is the git blob id, which can
//! be worked out from the copy. That also tells which page a flat name stands
//! for when two pages share it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use log::{info, warn};
use sha1::{Digest, Sha1};
use tokio::sync::Mutex;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::metadata::MetadataStore;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::vault::page_name_from_repo_path;

use crate::services::corpus_source::CorpusSourceKind;

/// Held while the mirror is filled and while it is pruned.
pub(crate) static MIRROR_IN_USE: Mutex<()> = Mutex::const_new(());

/// What the last sync recorded, against which a copy is judged.
pub struct SyncedPages {
    /// Repository path to change marker, for every page of the corpus.
    pub markers: HashMap<String, String>,
    /// The configured ingest base paths.
    pub base_paths: Vec<String>,
}

impl SyncedPages {
    /// Repository paths of the pages named `file_name` whose recorded text is
    /// `content`.
    fn paths_of<'a>(&'a self, file_name: &'a str, content: &str) -> Vec<&'a str> {
        let marker = blob_id(content);
        self.markers
            .iter()
            .filter(|(path, recorded)| {
                path.rsplit('/').next() == Some(file_name) && **recorded == marker
            })
            .map(|(path, _)| path.as_str())
            .collect()
    }

    fn identity(&self, path: &str) -> Option<String> {
        page_name_from_repo_path(path, &self.base_paths)
    }

    /// Whether the graph's node for `path` is built from that page and not from
    /// one that shares its identity: a `knowledge/` page wins that node, and
    /// between any others the answer is not known, so it is no.
    fn holds_its_node(&self, path: &str, identity: &str) -> bool {
        crate::services::github_sync_service::is_knowledge_path(path)
            || !self
                .markers
                .keys()
                .any(|other| other != path && self.identity(other).as_deref() == Some(identity))
    }

    /// Whether the copy `file_name` with the text `content` is the present text
    /// of a page for which `graph` has a node that `may_see` accepts.
    pub fn shows(
        &self,
        graph: &GraphData,
        file_name: &str,
        content: &str,
        may_see: impl Fn(&Node) -> bool,
    ) -> bool {
        let sources: Vec<String> = self
            .paths_of(file_name, content)
            .into_iter()
            .filter_map(|path| {
                let identity = self.identity(path)?;
                self.holds_its_node(path, &identity)
                    .then(|| format!("{identity}.md"))
            })
            .collect();
        // Every node is looked at whatever the answer, so that a hidden page and
        // an unknown one take the same time.
        graph
            .nodes
            .iter()
            .filter(|node| {
                let source = node.metadata.get("source_file");
                source.is_some_and(|s| sources.contains(s)) && may_see(node)
            })
            .count()
            > 0
    }
}

/// The id git gives a file with this text.
fn blob_id(content: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(format!("blob {}\0", content.len()));
    hasher.update(content);
    format!("{:x}", hasher.finalize())
}

/// Where a mirror lies: the pages, and the list of those it holds.
#[derive(Debug, Clone)]
pub struct MirrorPaths {
    pub pages: PathBuf,
    pub metadata: PathBuf,
}

impl MirrorPaths {
    /// The mirror of this process, when its corpus fills one.
    pub fn from_env() -> Option<Self> {
        Self::for_corpus(crate::services::corpus_source::corpus_source_kind())
    }

    /// Only a GitHub corpus fills a mirror (`FileService::initialize_local_storage`).
    fn for_corpus(kind: CorpusSourceKind) -> Option<Self> {
        (kind == CorpusSourceKind::GitHub).then(|| Self {
            pages: crate::services::file_service::MARKDOWN_DIR.into(),
            metadata: crate::services::file_service::METADATA_PATH.into(),
        })
    }

    /// Delete the copies whose page is withdrawn, gone or changed, and take them
    /// off the mirror's list. Call it only after a sync that read its source
    /// completely; `refused` says which pages that sync held back.
    ///
    /// Only a file the mirror wrote is touched: one on its list with a GitHub
    /// marker, a regular file directly in the folder, with the text it wrote.
    pub(crate) async fn prune(
        &self,
        synced: &SyncedPages,
        refused: impl Fn(&str) -> bool,
    ) -> Result<usize, String> {
        let Ok(_in_use) = MIRROR_IN_USE.try_lock() else {
            info!("The markdown mirror is being filled; it is pruned after the next sync");
            return Ok(0);
        };
        let text = match std::fs::read_to_string(&self.metadata) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(format!("reading the mirror's list: {e}")),
        };
        let mut list: MetadataStore =
            serde_json::from_str(&text).map_err(|e| format!("the mirror's list: {e}"))?;

        let mut removed = Vec::new();
        for (name, entry) in &list {
            if entry.file_blob_sha.is_none() {
                continue;
            }
            let Some(content) = self.read_own_copy(name, &entry.sha1) else {
                continue;
            };
            if synced
                .paths_of(name, &content)
                .iter()
                .any(|path| !refused(path))
            {
                continue;
            }
            match std::fs::remove_file(self.pages.join(name)) {
                Ok(()) => removed.push(name.clone()),
                Err(e) => warn!("A page could not be removed from the markdown mirror: {e}"),
            }
        }
        if removed.is_empty() {
            return Ok(0);
        }
        // Left on the list, a missing file would make the next start fetch the
        // whole corpus again.
        for name in &removed {
            list.remove(name);
        }
        let json = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?;
        let unfinished = self.metadata.with_extension("json.unfinished");
        std::fs::write(&unfinished, json)
            .and_then(|()| std::fs::rename(&unfinished, &self.metadata))
            .map_err(|e| format!("writing the mirror's list: {e}"))?;
        Ok(removed.len())
    }

    /// The text of the copy `name`, if it is the file the mirror wrote.
    fn read_own_copy(&self, name: &str, sha1: &str) -> Option<String> {
        let mut parts = Path::new(name).components();
        let plain = matches!(parts.next(), Some(std::path::Component::Normal(part)) if part == name)
            && parts.next().is_none()
            && name.ends_with(".md");
        if !plain {
            return None;
        }
        let path = self.pages.join(name);
        // Not `metadata`, which would follow a link.
        if !std::fs::symlink_metadata(&path).ok()?.is_file() {
            return None;
        }
        let content = std::fs::read_to_string(&path).ok()?;
        (format!("{:x}", Sha1::digest(&content)) == sha1).then_some(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blob_id_is_gits() {
        // `printf 'hello\n' | git hash-object --stdin`, and of nothing.
        assert_eq!(
            blob_id("hello\n"),
            "ce013625030ba8dba906f756967f9e9ca394464a"
        );
        assert_eq!(blob_id(""), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391");
    }

    #[test]
    fn a_local_corpus_has_no_mirror() {
        assert!(MirrorPaths::for_corpus(CorpusSourceKind::Local).is_none());
        assert!(MirrorPaths::for_corpus(CorpusSourceKind::GitHub).is_some());
    }
}
