//! Which copies in the flat markdown mirror may still be read, and how the mirror
//! follows the corpus (ADR-2040).
//!
//! `FileService` fills the mirror from GitHub once. After that each sync brings
//! the copies up to the pages it read ([`MirrorPaths::follow`]). Between two
//! syncs a copy says what a page was, not what it is, so it counts as current
//! only while the last sync recorded a page of that file name with exactly the
//! copy's text: GitHub's change marker is the git blob id, which can be worked
//! out from the copy. That also tells which page a flat name stands for when two
//! pages share it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use log::{info, warn};
use sha1::{Digest, Sha1};
use tokio::sync::RwLock;
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::models::metadata::MetadataStore;
use visionclaw_domain::models::node::Node;
use visionclaw_domain::vault::page_name_from_repo_path;

use crate::services::corpus_source::CorpusSourceKind;
use crate::services::file_service::FileService;

/// Written to while the mirror is filled, read while it follows a sync. Two syncs never follow at
/// once: they take turns.
pub(crate) static MIRROR_BEING_FILLED: RwLock<()> = RwLock::const_new(());

/// What the last sync recorded, against which a copy is judged.
pub struct SyncedPages {
    /// Repository path to change marker, for every page of the corpus, or for
    /// those that [`Self::suffix_for`] the copy in question gives.
    pub markers: HashMap<String, String>,
    /// The configured ingest base paths.
    pub base_paths: Vec<String>,
}

impl SyncedPages {
    /// What the path of each page ends with that has a part in judging the copy
    /// `file_name`: pages of that name, and pages with the identity of one.
    /// `A___B.md` and `A/B.md` are one identity, so only the last part counts.
    pub(crate) fn suffix_for(file_name: &str) -> String {
        let identity = visionclaw_domain::vault::page_name_from_path(file_name);
        format!("{}.md", identity.rsplit('/').next().unwrap_or_default())
    }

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

    /// Bring the copies up to what the sync that has just been recorded found.
    ///
    /// A copy is judged by its own text. It stays while a page of its name has that text. It goes
    /// when its page is known to be withdrawn, gone or changed, and the present text takes its
    /// place if the sync read one that may be mirrored. When nobody can tell, it stays, is not
    /// served, and the log says why.
    ///
    /// Only a file the mirror wrote is touched: one on its list with a GitHub marker, a regular
    /// file directly in the folder, with a text the list or a sync's record knows.
    pub(crate) async fn follow(&self, sync: &SyncOutcome<'_>) -> Result<Followed, String> {
        let mut done = Followed::default();
        let Ok(_not_filled) = MIRROR_BEING_FILLED.try_read() else {
            info!(
                "The markdown mirror is being filled; it is brought up to date after the next sync"
            );
            return Ok(done);
        };
        let text = match std::fs::read_to_string(&self.metadata) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(done),
            Err(e) => return Err(format!("reading the mirror's list: {e}")),
        };
        let mut list: MetadataStore =
            serde_json::from_str(&text).map_err(|e| format!("the mirror's list: {e}"))?;
        // An empty list makes the next start fill the mirror. One page on it would prevent that.
        if list.is_empty() {
            return Ok(done);
        }

        let before = by_name(sync.before);
        let after = by_name(&sync.after.markers);
        let mut fresh = self.present_texts(sync);
        let mut changed = false;
        let names: Vec<String> = list
            .iter()
            .filter(|(_, entry)| entry.file_blob_sha.is_some())
            .map(|(name, _)| name.clone())
            .collect();
        for name in names {
            let Some(content) = self.read_copy(&name) else {
                // Not a file the mirror could have written, or none at all.
                if std::fs::symlink_metadata(self.pages.join(&name)).is_ok() {
                    fresh.remove(name.as_str());
                }
                continue;
            };
            let was = before.get(name.as_str()).map_or(&[][..], Vec::as_slice);
            let is = after.get(name.as_str()).map_or(&[][..], Vec::as_slice);
            let marker = blob_id(&content);
            let sha1 = format!("{:x}", Sha1::digest(&content));
            let listed_text = list[&name].sha1 == sha1;
            if is
                .iter()
                .any(|(path, now)| *now == marker && !(sync.refused)(path))
            {
                // Two pages of one name can leave the text of one and the entry of the other.
                if !listed_text {
                    if let Some(entry) = list.get_mut(&name) {
                        entry.sha1 = sha1;
                        entry.file_blob_sha = Some(marker);
                        changed = true;
                    }
                }
                fresh.remove(name.as_str());
                continue;
            }
            let sources: Vec<&str> = was
                .iter()
                .filter(|(_, then)| *then == marker)
                .map(|(path, _)| *path)
                .collect();
            if !listed_text && sources.is_empty() {
                fresh.remove(name.as_str());
                done.held.push((
                    name,
                    "its text is not one the mirror is known to have written",
                ));
                continue;
            }
            // A page that failed has an empty marker: nobody knows what it is now.
            let unread = |path: &str| is.iter().any(|(p, now)| *p == path && now.is_empty());
            let reason = if sources.is_empty() {
                // Which page it was is not known, so every page of that name counts.
                if is.iter().any(|(_, now)| now.is_empty()) {
                    Some("a page of that name could not be read")
                } else if !sync.listing_complete {
                    Some("the listing of the corpus was incomplete")
                } else {
                    None
                }
            } else if sources.iter().any(|path| unread(path)) {
                Some("its page could not be read")
            } else {
                None
            };
            if fresh.contains_key(name.as_str()) {
                continue;
            }
            if let Some(reason) = reason {
                done.held.push((name, reason));
                continue;
            }
            match std::fs::remove_file(self.pages.join(&name)) {
                Ok(()) => {
                    // Left on the list, a missing file would make the next start fetch the whole
                    // corpus again.
                    list.remove(&name);
                    done.removed += 1;
                }
                Err(e) => warn!("A page could not be removed from the markdown mirror: {e}"),
            }
        }

        for (name, (path, content)) in fresh {
            // A file that is not on the list is somebody else's.
            let theirs = std::fs::symlink_metadata(self.pages.join(name)).is_ok()
                && list.get(name).is_none_or(|e| e.file_blob_sha.is_none());
            if theirs {
                continue;
            }
            let unfinished = self.pages.join(format!("{name}.unfinished"));
            let written = std::fs::write(&unfinished, content)
                .and_then(|()| std::fs::rename(&unfinished, self.pages.join(name)));
            match written {
                Ok(()) => {
                    let entry = FileService::mirrored_metadata(
                        name,
                        content,
                        sync.after.markers[path].clone(),
                        list.get(name),
                    );
                    list.insert(name.to_string(), entry);
                    done.written += 1;
                }
                Err(e) => warn!("A page could not be written to the markdown mirror: {e}"),
            }
        }

        if changed || done.removed > 0 || done.written > 0 {
            let json = serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?;
            let unfinished = self.metadata.with_extension("json.unfinished");
            std::fs::write(&unfinished, json)
                .and_then(|()| std::fs::rename(&unfinished, &self.metadata))
                .map_err(|e| format!("writing the mirror's list: {e}"))?;
        }
        Ok(done)
    }

    /// For each file name the page whose text belongs there, of those this sync read: the text it
    /// recorded, of a page that may be mirrored and that holds its node, a knowledge page first.
    fn present_texts<'a>(&self, sync: &'a SyncOutcome<'_>) -> HashMap<&'a str, (&'a str, &'a str)> {
        let mut pages: Vec<(&str, &str)> = sync
            .read
            .iter()
            .filter(|(path, content)| {
                !(sync.refused)(path)
                    && FileService::mirror_admits(content, path)
                    && sync.after.markers.get(*path) == Some(&blob_id(content))
                    && sync
                        .after
                        .identity(path)
                        .is_some_and(|identity| sync.after.holds_its_node(path, &identity))
            })
            .map(|(path, content)| (path.as_str(), content.as_str()))
            .collect();
        pages.sort_unstable_by_key(|(path, _)| {
            (
                !crate::services::github_sync_service::is_knowledge_path(path),
                *path,
            )
        });
        let mut fresh = HashMap::new();
        for (path, content) in pages {
            let name = file_name(path);
            if is_plain_name(name) {
                fresh.entry(name).or_insert((path, content));
            }
        }
        fresh
    }

    /// Whether the file `path` belongs to already has the text `content`, so that a sync need not
    /// keep it.
    pub(crate) fn has(&self, path: &str, content: &str) -> bool {
        self.read_copy(file_name(path)).as_deref() == Some(content)
    }

    /// The text of the file `name`, if it is one the mirror could have written.
    fn read_copy(&self, name: &str) -> Option<String> {
        if !is_plain_name(name) {
            return None;
        }
        let path = self.pages.join(name);
        // Not `metadata`, which would follow a link.
        if !std::fs::symlink_metadata(&path).ok()?.is_file() {
            return None;
        }
        std::fs::read_to_string(&path).ok()
    }
}

/// What a sync knows when it has recorded its outcome.
pub(crate) struct SyncOutcome<'a> {
    /// The pages recorded before it, path to marker.
    pub before: &'a HashMap<String, String>,
    /// The pages recorded now. A page that could not be read has an empty marker.
    pub after: &'a SyncedPages,
    /// Whether a page that is not listed is gone.
    pub listing_complete: bool,
    /// Whether this sync held the page at this path back.
    pub refused: &'a (dyn Fn(&str) -> bool + Send + Sync),
    /// The texts it read that the mirror did not have, by path.
    pub read: &'a HashMap<String, String>,
}

/// What [`MirrorPaths::follow`] did.
#[derive(Debug, Default)]
pub(crate) struct Followed {
    pub removed: usize,
    pub written: usize,
    /// Copies that are not current and stay all the same, with the reason.
    pub held: Vec<(String, &'static str)>,
}

/// A page's path and its marker.
type Page<'a> = (&'a str, &'a str);

/// The pages of each file name.
fn by_name(markers: &HashMap<String, String>) -> HashMap<&str, Vec<Page<'_>>> {
    let mut pages: HashMap<&str, Vec<_>> = HashMap::new();
    for (path, marker) in markers {
        pages
            .entry(file_name(path))
            .or_default()
            .push((path.as_str(), marker.as_str()));
    }
    pages
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Whether `name` names a markdown file directly in the mirror's folder.
fn is_plain_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!(parts.next(), Some(std::path::Component::Normal(part)) if part == name)
        && parts.next().is_none()
        && name.ends_with(".md")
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

    /// Outdated copies nobody can judge stay, and each says why.
    #[tokio::test]
    async fn what_is_held_back_is_reported_with_its_reason() {
        let dir = tempfile::tempdir().unwrap();
        let mirror = MirrorPaths {
            pages: dir.path().into(),
            metadata: dir.path().join("metadata.json"),
        };
        let mut list = MetadataStore::new();
        for name in ["Unread.md", "Unlisted.md", "Gone.md", "Foreign.md"] {
            std::fs::write(dir.path().join(name), "old").unwrap();
            let entry = FileService::mirrored_metadata(name, "old", "blob".into(), None);
            list.insert(name.into(), entry);
        }
        std::fs::write(dir.path().join("Foreign.md"), "not the mirror's").unwrap();
        std::fs::write(&mirror.metadata, serde_json::to_string(&list).unwrap()).unwrap();

        let before = HashMap::from([
            ("knowledge/Unread.md".to_string(), blob_id("old")),
            ("knowledge/Gone.md".to_string(), blob_id("old")),
        ]);
        let after = SyncedPages {
            markers: HashMap::from([("knowledge/Unread.md".to_string(), String::new())]),
            base_paths: vec!["knowledge".into()],
        };
        let mut done = mirror
            .follow(&SyncOutcome {
                before: &before,
                after: &after,
                listing_complete: false,
                refused: &|_| false,
                read: &HashMap::new(),
            })
            .await
            .unwrap();
        done.held.sort();
        let reasons = [
            (
                "Foreign.md",
                "its text is not one the mirror is known to have written",
            ),
            ("Unlisted.md", "the listing of the corpus was incomplete"),
            ("Unread.md", "its page could not be read"),
        ];
        assert_eq!(
            done.held,
            reasons.map(|(name, why)| (name.to_string(), why))
        );
        assert_eq!((done.removed, done.written), (1, 0));
        assert!(!dir.path().join("Gone.md").exists());
    }

    #[test]
    fn a_local_corpus_has_no_mirror() {
        assert!(MirrorPaths::for_corpus(CorpusSourceKind::Local).is_none());
        assert!(MirrorPaths::for_corpus(CorpusSourceKind::GitHub).is_some());
    }
}
