//! Titles and passages of candidates, from the corpus as it is now (ADR-2280, point 5).
//!
//! The store has places and digests, no text. This reads the pages when someone asks, through
//! [`CorpusSource`] and not from the Markdown mirror, which a local corpus does not fill.
//!
//! It is also the second half of the page check. The graph and the record of unpublished pages
//! know only what the last sync found, so a file that has turned private since is noticed here:
//! [`PresentCorpus::public_pages`] leaves it out, and what names it is not shown.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::stream::StreamExt;
use tokio::sync::Mutex;
use vault_core::vocabulary::Vocabulary;
use visionclaw_candidate::{Excerpt, PageName};
use visionclaw_domain::utils::visibility_filter::HiddenLinks;
use visionclaw_domain::vault::{page_name_from_repo_path, parse, Rules};

use crate::services::corpus_source::{CorpusPage, CorpusSource};

/// How long a listing is used again. A listing goes through the whole corpus, and a person steps
/// through several candidates in a minute. It only tells which file has a name: whether that file
/// is public is read from the file every time.
const LISTING_KEPT: Duration = Duration::from_secs(30);

/// How many files are fetched at the same time, as many as a sync does.
const FETCHED_AT_ONCE: usize = 8;

/// The corpus could not be listed. It never says which page was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the corpus cannot be read")]
pub struct CorpusUnreadable;

/// A file that the listing has could not be read.
struct FileUnreadable;

/// A page that is public in the corpus at this moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresentPage {
    /// Its title, or else its name.
    pub title: String,
    /// The text of every file with its name: a page and its working twin share one.
    files: Vec<String>,
}

impl PresentPage {
    /// The passage at `excerpt` if its bytes still have the digest, and `None` if not.
    ///
    /// Links to pages that are not public are taken out by `hidden`. Where one is in or beside
    /// the passage, the whole lines are shown without it: a passage that begins or ends within a
    /// link would keep a piece of the name.
    #[must_use]
    pub fn passage(&self, excerpt: &Excerpt, hidden: Option<&HiddenLinks>) -> Option<String> {
        let read = |file: &String| {
            let text = excerpt.read(file.as_bytes())?;
            let start = usize::try_from(excerpt.location.start()).ok()?;
            let end = start + text.len();
            let from = file[..start].rfind('\n').map_or(0, |at| at + 1);
            let to = file[end..].find('\n').map_or(file.len(), |at| end + at);
            let lines = &file[from..to];
            let cut = hidden.map(|links| links.cut(lines));
            Some(match cut.filter(|cut| cut != lines) {
                Some(cut) => cut,
                None => text.to_string(),
            })
        };
        self.files.iter().find_map(read)
    }
}

struct Listing {
    files: HashMap<String, Vec<CorpusPage>>,
    vocabulary: Option<Vocabulary>,
}

/// The corpus the server reads, asked for single pages.
pub struct PresentCorpus {
    source: Arc<dyn CorpusSource>,
    kept: Mutex<Option<(Instant, Arc<Listing>)>>,
}

impl PresentCorpus {
    /// Read from `source`, the one the sync reads.
    #[must_use]
    pub fn new(source: Arc<dyn CorpusSource>) -> Self {
        Self {
            source,
            kept: Mutex::new(None),
        }
    }

    /// Those of `names` that are pages of the corpus and public in it now. A name that is left
    /// out has no file, or at least one file that is not public or cannot be read. So one bad file
    /// hides what names it and nothing else, and is not told from a page that is not there.
    ///
    /// # Errors
    /// [`CorpusUnreadable`] if the corpus cannot be listed. If a file cannot be read, that is asked
    /// again: a corpus that is out of reach is no corpus without pages.
    pub async fn public_pages(
        &self,
        names: &BTreeSet<PageName>,
    ) -> Result<HashMap<PageName, PresentPage>, CorpusUnreadable> {
        if names.is_empty() {
            return Ok(HashMap::new());
        }
        let (listing, kept) = self.listing().await?;
        let (public, all_read) = self.read_all(names, &listing).await;
        if all_read || !kept {
            return Ok(public);
        }
        // A listing kept from before may have a file that is gone, or a corpus that is out of reach.
        *self.kept.lock().await = None;
        let (listing, _) = self.listing().await?;
        Ok(self.read_all(names, &listing).await.0)
    }

    /// The public ones, and whether every file could be read.
    async fn read_all(
        &self,
        names: &BTreeSet<PageName>,
        listing: &Listing,
    ) -> (HashMap<PageName, PresentPage>, bool) {
        let mut public = HashMap::new();
        let mut all_read = true;
        // Of its own names: a borrowed one keeps the future from being `Send`, which a room needs.
        let mut pages = futures::stream::iter(names.iter().cloned())
            .map(|name| async move {
                let page = self.read(&name, listing).await;
                (name, page)
            })
            .buffer_unordered(FETCHED_AT_ONCE);
        while let Some((name, page)) = pages.next().await {
            match page {
                Ok(Some(page)) => {
                    public.insert(name, page);
                }
                Ok(None) => {}
                Err(FileUnreadable) => all_read = false,
            }
        }
        (public, all_read)
    }

    async fn read(
        &self,
        name: &PageName,
        listing: &Listing,
    ) -> Result<Option<PresentPage>, FileUnreadable> {
        let Some(found) = listing.files.get(name.as_str()) else {
            return Ok(None);
        };
        let mut title = None;
        let mut files = Vec::with_capacity(found.len());
        for file in found {
            let text = self.source.fetch_page(file).await;
            let text = text.map_err(|_| FileUnreadable)?;
            let rules = Rules::for_path(&file.path, listing.vocabulary.as_ref());
            let page = parse(&text, rules);
            if !page.public {
                return Ok(None);
            }
            title = title.or(page.title);
            files.push(text);
        }
        let title = title.unwrap_or_else(|| name.to_string());
        Ok(Some(PresentPage { title, files }))
    }

    /// The listing, and whether it is one from before.
    async fn listing(&self) -> Result<(Arc<Listing>, bool), CorpusUnreadable> {
        // Held while listing, so that several requests at once make one listing.
        let mut kept = self.kept.lock().await;
        if let Some((at, listing)) = kept.as_ref() {
            if at.elapsed() < LISTING_KEPT {
                return Ok((listing.clone(), true));
            }
        }
        let listed = self.source.list_pages().await;
        let vocabulary = self.source.vocabulary().await;
        let mut files: HashMap<String, Vec<CorpusPage>> = HashMap::new();
        for page in listed.map_err(|_| CorpusUnreadable)? {
            if let Some(name) = page_name_from_repo_path(&page.path, self.source.base_paths()) {
                files.entry(name).or_default().push(page);
            }
        }
        let listing = Arc::new(Listing {
            files,
            vocabulary: vocabulary.map_err(|_| CorpusUnreadable)?,
        });
        *kept = Some((Instant::now(), listing.clone()));
        Ok((listing, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::corpus_source::LocalDirectorySource;
    use visionclaw_candidate::ByteRange;
    use visionclaw_domain::models::{graph::GraphData, node::Node};

    const PUBLIC: &str = "---\npublic: true\ntitle: The Kettle\n---\n";

    fn vault(files: &[(&str, &str)]) -> (tempfile::TempDir, PresentCorpus) {
        let dir = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let bases = vec!["knowledge".into(), "working".into()];
        let source = LocalDirectorySource::new(dir.path(), bases);
        (dir, PresentCorpus::new(Arc::new(source)))
    }

    fn names(names: &[&str]) -> BTreeSet<PageName> {
        names.iter().map(|n| PageName::new(*n).unwrap()).collect()
    }

    fn at(file: &str, passage: &str) -> Excerpt {
        let start = file.find(passage).unwrap();
        let range = |n: usize| u32::try_from(n).unwrap();
        let place = ByteRange::new(range(start), range(start + passage.len())).unwrap();
        Excerpt::of(file.as_bytes(), place).unwrap()
    }

    #[tokio::test]
    async fn only_pages_that_are_public_in_the_file_now_are_given() {
        let kettle = format!("{PUBLIC}It boils.\n");
        let (dir, corpus) = vault(&[
            ("knowledge/Kettle.md", &kettle),
            ("knowledge/Old___Pot.md", "---\npublic: true\n---\nOld.\n"),
            ("knowledge/Diary.md", "---\npublic: false\n---\nNo.\n"),
            ("knowledge/Twice.md", "---\npublic: true\n---\nYes.\n"),
            ("working/Twice.md", "---\ntitle: Note\n---\nMine.\n"),
        ]);
        let asked = names(&["Kettle", "Old/Pot", "Diary", "Twice", "Nowhere"]);
        let found = corpus.public_pages(&asked).await.unwrap();
        let kept: BTreeSet<PageName> = found.keys().cloned().collect();
        assert_eq!(kept, names(&["Kettle", "Old/Pot"]));
        let page = &found[&PageName::new("Kettle").unwrap()];
        assert_eq!(page.title, "The Kettle");
        assert_eq!(found[&PageName::new("Old/Pot").unwrap()].title, "Old/Pot");
        let boils = at(&kettle, "It boils.");
        assert_eq!(page.passage(&boils, None).as_deref(), Some("It boils."));

        // The listing is kept, and the file is read again all the same.
        let file = dir.path().join("knowledge/Kettle.md");
        std::fs::write(&file, kettle.replace("boils", "sings")).unwrap();
        let asked = names(&["Kettle"]);
        let found = corpus.public_pages(&asked).await.unwrap();
        let page = &found[&PageName::new("Kettle").unwrap()];
        assert_eq!(page.passage(&boils, None), None);
        std::fs::write(&file, kettle.replace("true", "no")).unwrap();
        assert!(corpus.public_pages(&asked).await.unwrap().is_empty());

        // Deleted: no page from then on, though the kept listing still has it, and no error that
        // would tell it from one that never was.
        std::fs::remove_file(&file).unwrap();
        assert!(corpus.public_pages(&asked).await.unwrap().is_empty());

        // One that is there and cannot be read is left out, and the others are given.
        std::fs::write(&file, [0xff, 0xfe]).unwrap();
        *corpus.kept.lock().await = None;
        for _ in 0..2 {
            let found = corpus.public_pages(&names(&["Kettle", "Old/Pot"])).await;
            let kept: BTreeSet<PageName> = found.unwrap().into_keys().collect();
            assert_eq!(kept, names(&["Old/Pot"]));
        }
        // The whole corpus out of reach is an error, also while a listing from before is kept.
        for base in ["knowledge", "working"] {
            std::fs::rename(
                dir.path().join(base),
                dir.path().join(format!("{base} away")),
            )
            .unwrap();
        }
        assert!(corpus.public_pages(&asked).await.is_err());
    }

    #[tokio::test]
    async fn a_corpus_that_is_not_there_is_an_error_and_not_an_empty_one() {
        let (_dir, corpus) = vault(&[]);
        let read = corpus.public_pages(&names(&["Kettle"])).await;
        assert_eq!(read, Err(CorpusUnreadable));
    }

    #[test]
    fn no_piece_of_a_hidden_name_is_left_at_the_edge_of_a_passage() {
        let mut node = Node::new("Secret Cellar".into());
        node.id = 1;
        let graph = GraphData {
            nodes: vec![node],
            ..Default::default()
        };
        let hidden = HiddenLinks::for_caller(&graph, None, true).unwrap();
        let file = "First line.\nBelow it is [[Secret Cellar]] and a door.\nLast line.\n";
        let page = PresentPage {
            title: String::new(),
            files: vec![file.into()],
        };
        for passage in ["Below it is [[Secret", "Cellar]] and a door.", "a door."] {
            let shown = page.passage(&at(file, passage), Some(&hidden)).unwrap();
            assert!(
                !shown.contains("Secret") && !shown.contains("Cellar"),
                "{shown}"
            );
            assert!(shown.contains("a door."), "{shown}");
        }
        let last = page.passage(&at(file, "Last line."), Some(&hidden));
        assert_eq!(last.as_deref(), Some("Last line."));
    }
}
