//! Titles and passages of candidates, from the corpus as it is now (ADR-2280, point 5).
//!
//! The store has places and digests, no text. This reads the pages when someone asks, through
//! [`CorpusSource`] and not from the Markdown mirror, which a local corpus does not fill.
//!
//! It is also the second half of the page check. The graph and the record of unpublished pages
//! know only what the last sync found, so a file that has turned private since is noticed here:
//! [`PresentCorpus::public_pages`] leaves it out, and what names it is not shown.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use futures::future::{BoxFuture, FutureExt, Shared};
use futures::stream::StreamExt;
use tokio::runtime::Handle;
use tracing::instrument::WithSubscriber;
use tracing::Dispatch;
use vault_core::vocabulary::Vocabulary;
use visionclaw_candidate::{Excerpt, PageName};
use visionclaw_domain::utils::visibility_filter::HiddenLinks;
use visionclaw_domain::vault::{page_name_from_repo_path, parse, Rules};

use crate::services::corpus_source::{CorpusPage, CorpusSource};

/// How long a listing is used again. A listing goes through the whole corpus, and a person steps
/// through several candidates in a minute. It only tells which file has a name: whether that file
/// is public is read from the file every time.
const LISTING_KEPT: Duration = Duration::from_secs(30);

/// How long a request goes by a listing that may lack pages, as one made while a folder is locked.
/// What it lacks is not known to be gone, and is there again once the folder is open: a person is not
/// told for all of [`LISTING_KEPT`] that there is no such question. A room has none made for it, for
/// the reason given at [`LISTING_FAILED_KEPT`], and goes by the new one once a request has it.
const INCOMPLETE_KEPT: Duration = Duration::from_secs(1);

/// A listing that may lack pages and took long is kept for this many times as long as it took, though
/// never longer than [`LISTING_KEPT`]. GitHub may cut every listing of a large corpus short, and to
/// list it at each request would hold up the person and use up what GitHub allows.
const INCOMPLETE_KEPT_TIMES: u32 = 10;

/// How old a listing may be before a room that is shown a question has the next one made meanwhile.
/// So while it goes on asking, it does not wait for a listing that takes less than the rest of
/// [`LISTING_KEPT`]. None is used for longer than that all the same. A request does not do this: its
/// answer would be there before the listing ends, and a page moved just after it would be missed.
const LISTING_RENEWED: Duration = Duration::from_secs(15);

/// How long after a listing that failed a room does not have another one made. It looks every second,
/// and each failure costs requests to GitHub, which allows only so many in an hour. A person's
/// request does not go by this: it tries anew, so it is answered as soon as the corpus is back, and
/// then the rooms are too.
const LISTING_FAILED_KEPT: Duration = Duration::from_secs(30);

/// All that is ever logged here: the same words whether somebody reads a question or shows one.
const NOT_LISTED: &str =
    "Co-analysis: the corpus could not be listed, which questions need; the next sync logs why";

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
    /// How long a request may use it again.
    serves_requests: Duration,
}

/// How long a request uses a listing again that took `took` to make.
fn serves_requests(complete: bool, took: Duration) -> Duration {
    if complete {
        LISTING_KEPT
    } else {
        let long = took.saturating_mul(INCOMPLETE_KEPT_TIMES);
        long.clamp(INCOMPLETE_KEPT, LISTING_KEPT)
    }
}

/// A listing that is being made, for everybody who waits for it.
type Making = Shared<BoxFuture<'static, Result<Arc<Listing>, CorpusUnreadable>>>;

#[derive(Default)]
struct Listings {
    kept: Option<(Instant, Arc<Listing>)>,
    making: Option<Making>,
    /// When a listing failed that was logged, unless one was made since.
    failed: Option<Instant>,
}

impl Listings {
    fn has_just_failed(&self) -> bool {
        self.failed
            .is_some_and(|at| at.elapsed() < LISTING_FAILED_KEPT)
    }
}

/// The corpus the server reads, asked for single pages.
pub struct PresentCorpus {
    source: Arc<dyn CorpusSource>,
    listings: Arc<Mutex<Listings>>,
}

impl PresentCorpus {
    /// Read from `source`, the one the sync reads.
    #[must_use]
    pub fn new(source: Arc<dyn CorpusSource>) -> Self {
        Self {
            source,
            listings: Arc::default(),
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
        let (listing, kept) = self.listing(false).await?;
        let (public, all_read) = self.read_all(names, &listing).await;
        if all_read || !kept {
            return Ok(public);
        }
        // A listing kept from before may have a file that is gone, or a corpus that is out of reach.
        held(&self.listings).kept = None;
        let (listing, _) = self.listing(false).await?;
        Ok(self.read_all(names, &listing).await.0)
    }

    /// The same for whoever looks again every second. A file that cannot be read hides its page
    /// here too, but the corpus is not listed anew for it each time: the next listing, which is at
    /// most [`LISTING_RENEWED`] away, says whether it is somewhere else now.
    ///
    /// This may take as long as a listing does.
    ///
    /// # Errors
    /// [`CorpusUnreadable`] if the corpus cannot be listed, or could not be just before
    /// ([`LISTING_FAILED_KEPT`]).
    pub async fn public_pages_as_listed(
        &self,
        names: &BTreeSet<PageName>,
    ) -> Result<HashMap<PageName, PresentPage>, CorpusUnreadable> {
        let (listing, _) = self.listing(true).await?;
        Ok(self.read_all(names, &listing).await.0)
    }

    /// The public ones, and whether every file could be read.
    async fn read_all(
        &self,
        names: &BTreeSet<PageName>,
        listing: &Arc<Listing>,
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
        listing: &Arc<Listing>,
    ) -> Result<Option<PresentPage>, FileUnreadable> {
        let Some(found) = listing.files.get(name.as_str()) else {
            return Ok(None);
        };
        let mut texts = Vec::with_capacity(found.len());
        for file in found {
            // Not logged, as the listing is not (`make`): a source may name the page it fetches.
            let text = self.source.fetch_page(file);
            let text = text.with_subscriber(Dispatch::none()).await;
            texts.push((file.path.clone(), text.map_err(|_| FileUnreadable)?));
        }
        let (name, listing) = (name.clone(), listing.clone());
        // A long page takes milliseconds, and rooms share the thread that asks.
        let read = tokio::task::spawn_blocking(move || {
            let mut title = None;
            let mut files = Vec::with_capacity(texts.len());
            for (path, text) in texts {
                let rules = Rules::for_path(&path, listing.vocabulary.as_ref());
                let page = parse(&text, rules);
                if !page.public {
                    return None;
                }
                title = title.or(page.title);
                files.push(text);
            }
            let title = title.unwrap_or_else(|| name.to_string());
            Some(PresentPage { title, files })
        });
        read.await.map_err(|_| FileUnreadable)
    }

    /// The listing, and whether it is one from before.
    ///
    /// One listing is made at a time, and it is finished and kept also if nobody waits any more:
    /// a corpus that takes long to list would otherwise never have been listed. To `renew` is to have
    /// the next one made while the kept one serves, from [`LISTING_RENEWED`] on. Whoever renews has
    /// none made for [`LISTING_FAILED_KEPT`] after one that failed. Whoever does not renew has a new
    /// one made sooner if the kept one may lack pages ([`INCOMPLETE_KEPT`]).
    async fn listing(&self, renew: bool) -> Result<(Arc<Listing>, bool), CorpusUnreadable> {
        let making = {
            let mut listings = held(&self.listings);
            let kept = listings.kept.as_ref();
            let kept = kept.filter(|(at, listing)| {
                let serves = if renew {
                    LISTING_KEPT
                } else {
                    listing.serves_requests
                };
                at.elapsed() < serves
            });
            let kept = kept.map(|(at, listing)| (at.elapsed(), listing.clone()));
            let making = match (&kept, &listings.making) {
                (Some((age, _)), _) if !renew || *age < LISTING_RENEWED => None,
                // One that has ended in a panic still stands there.
                (_, Some(making)) if making.peek().is_none() => Some(making.clone()),
                _ if renew && listings.has_just_failed() => None,
                _ => {
                    let making = self.make();
                    listings.making = Some(making.clone());
                    Some(making)
                }
            };
            match (kept, making) {
                (Some((_, listing)), _) => return Ok((listing, true)),
                (None, Some(making)) => making,
                (None, None) => return Err(CorpusUnreadable),
            }
        };
        Ok((making.await?, false))
    }

    /// Begin a listing, on the blocking pool: it asks for the state of every file.
    fn make(&self) -> Making {
        let (source, listings) = (self.source.clone(), self.listings.clone());
        let runtime = Handle::current();
        let made = tokio::task::spawn_blocking(move || {
            // Nothing of it is logged but that it failed. The source says how many pages it found
            // and what it could not read, and says so at every sync too; a line at another time
            // would tell that somebody reads a question, or shows one.
            //
            // A trap: if the first use of a `tracing::` macro in the process falls in here, `tracing`
            // may keep "nobody listens" for that line of code, and it stays silent for good, for the
            // sync and everybody else too. `log::` macros are not kept so. This file, the corpus
            // sources, the GitHub client and the parsers of pages use only those, so just debug lines
            // of libraries could be lost. Use `log::` in whatever is called from here, or by `read`.
            let made = tracing::dispatcher::with_default(&Dispatch::none(), || {
                runtime.block_on(list(&*source))
            });
            let (before, is_news) = {
                let mut listings = held(&listings);
                listings.making = None;
                match &made {
                    Ok(listing) => {
                        listings.failed = None;
                        let kept = (Instant::now(), listing.clone());
                        (listings.kept.replace(kept), false)
                    }
                    Err(_) => {
                        let is_news = !listings.has_just_failed();
                        if is_news {
                            listings.failed = Some(Instant::now());
                        }
                        (None, is_news)
                    }
                }
            };
            drop(before);
            if is_news {
                log::warn!("{NOT_LISTED}");
            }
            made
        });
        let made = async move { made.await.unwrap_or(Err(CorpusUnreadable)) };
        made.boxed().shared()
    }
}

/// Nothing is left half done under this lock.
fn held(listings: &Mutex<Listings>) -> MutexGuard<'_, Listings> {
    listings.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn list(source: &dyn CorpusSource) -> Result<Arc<Listing>, CorpusUnreadable> {
    let (begun, incomplete_before) = (Instant::now(), source.incomplete_listings());
    let listed = source.list_pages().await;
    // As a sync tells it. The count is for all who list, so an incomplete listing of a sync at the
    // same time makes this one count as incomplete too: then it is only made again sooner.
    let complete = source.incomplete_listings() == incomplete_before;
    let took = begun.elapsed();
    let vocabulary = source.vocabulary().await;
    let mut files: HashMap<String, Vec<CorpusPage>> = HashMap::new();
    for page in listed.map_err(|_| CorpusUnreadable)? {
        if let Some(name) = page_name_from_repo_path(&page.path, source.base_paths()) {
            files.entry(name).or_default().push(page);
        }
    }
    Ok(Arc::new(Listing {
        files,
        vocabulary: vocabulary.map_err(|_| CorpusUnreadable)?,
        serves_requests: serves_requests(complete, took),
    }))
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
        held(&corpus.listings).kept = None;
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

    /// A vault that takes as long to list as a test says.
    struct Slow {
        vault: LocalDirectorySource,
        takes: Duration,
        fails: std::sync::atomic::AtomicBool,
        listed: std::sync::atomic::AtomicUsize,
        /// The listings lack the page `Kettle`, and say that they may lack something.
        lacks_kettle: std::sync::atomic::AtomicBool,
        incomplete: std::sync::atomic::AtomicU64,
    }

    #[async_trait::async_trait]
    impl CorpusSource for Slow {
        fn describe(&self) -> crate::services::corpus_source::SourceDescriptor {
            self.vault.describe()
        }
        fn base_paths(&self) -> &[String] {
            self.vault.base_paths()
        }
        async fn list_pages(&self) -> Result<Vec<CorpusPage>, String> {
            self.listed
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            tokio::time::sleep(self.takes).await;
            if self.fails.load(std::sync::atomic::Ordering::SeqCst) {
                return Err("out of reach".into());
            }
            let mut pages = self.vault.list_pages().await?;
            if self.lacks_kettle.load(std::sync::atomic::Ordering::SeqCst) {
                self.incomplete
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                pages.retain(|page| page.name != "Kettle.md");
            }
            Ok(pages)
        }
        fn incomplete_listings(&self) -> u64 {
            self.incomplete.load(std::sync::atomic::Ordering::SeqCst)
        }
        async fn list_pages_under(&self, prefix: &str) -> Result<Vec<CorpusPage>, String> {
            self.vault.list_pages_under(prefix).await
        }
        async fn fetch_page(&self, page: &CorpusPage) -> Result<String, String> {
            self.vault.fetch_page(page).await
        }
    }

    /// Minor finding 3 of the review of pull request 228: whoever gives up waiting used to end the
    /// listing with it, so a corpus that takes longer to list than a room waits was never listed.
    #[tokio::test]
    async fn a_listing_nobody_waits_for_is_finished_and_kept_and_renewed_before_it_ends() {
        let kettle = format!("{PUBLIC}It boils.\n");
        let (dir, _) = vault(&[("knowledge/Kettle.md", &kettle)]);
        let takes = Duration::from_millis(300);
        let source = Arc::new(Slow {
            vault: LocalDirectorySource::new(dir.path(), vec!["knowledge".into()]),
            takes,
            fails: Default::default(),
            listed: Default::default(),
            lacks_kettle: Default::default(),
            incomplete: Default::default(),
        });
        let corpus = PresentCorpus::new(source.clone());
        let listed = || source.listed.load(std::sync::atomic::Ordering::SeqCst);
        let asked = names(&["Kettle"]);
        // Three who ask at once and wait too short a time share one listing.
        let short = || tokio::time::timeout(takes / 6, corpus.public_pages_as_listed(&asked));
        let gave_up = futures::join!(short(), short(), short());
        assert!(gave_up.0.is_err() && gave_up.1.is_err() && gave_up.2.is_err());
        tokio::time::sleep(takes * 2).await;
        let found = short().await.expect("it was kept").unwrap();
        assert_eq!((found.len(), listed()), (1, 1));

        // An older one still serves while the next is made, which is made once.
        let aged = |by: Duration| {
            let mut listings = held(&corpus.listings);
            let kept = listings.kept.as_mut().unwrap();
            kept.0 = Instant::now().checked_sub(by).unwrap();
        };
        aged(LISTING_RENEWED);
        // Not for a request, whose answer would be there before the listing ends: what is moved
        // just then would be missed for as long as the listing is kept.
        assert_eq!(corpus.public_pages(&asked).await.unwrap().len(), 1);
        assert!(held(&corpus.listings).making.is_none());
        for _ in 0..3 {
            let found = short().await.expect("the older one serves").unwrap();
            assert_eq!(found.len(), 1);
        }
        assert_eq!(listed(), 2);
        tokio::time::sleep(takes * 2).await;
        assert!(held(&corpus.listings).kept.as_ref().unwrap().0.elapsed() < LISTING_RENEWED);

        // But never longer than it is kept.
        aged(LISTING_KEPT);
        assert!(short().await.is_err(), "it waits for the next");
    }

    /// Second look at pull request 228: a listing that failed was made again at every look, once a
    /// second, and nothing said so. What is logged is in `tests/candidate_routes.rs`.
    #[tokio::test]
    async fn a_listing_that_failed_is_not_made_again_at_every_look() {
        use std::sync::atomic::Ordering::SeqCst;
        let kettle = format!("{PUBLIC}It boils.\n");
        let (dir, _) = vault(&[("knowledge/Kettle.md", &kettle)]);
        let source = Arc::new(Slow {
            vault: LocalDirectorySource::new(dir.path(), vec!["knowledge".into()]),
            takes: Duration::ZERO,
            fails: true.into(),
            listed: Default::default(),
            lacks_kettle: Default::default(),
            incomplete: Default::default(),
        });
        let corpus = PresentCorpus::new(source.clone());
        let listed = || source.listed.load(SeqCst);
        let asked = names(&["Kettle"]);
        let looks = async || {
            for _ in 0..3 {
                let look = corpus.public_pages_as_listed(&asked).await;
                assert_eq!(look, Err(CorpusUnreadable));
            }
        };
        looks().await;
        assert_eq!(listed(), 1);
        // A request tries anew each time, as before, and does not put off the next look's try.
        let failed = held(&corpus.listings).failed;
        for _ in 0..2 {
            let read = corpus.public_pages(&asked).await;
            assert_eq!(read, Err(CorpusUnreadable));
        }
        assert_eq!((listed(), held(&corpus.listings).failed), (3, failed));

        // Remembered for so long and no longer.
        let long_ago = Instant::now().checked_sub(LISTING_FAILED_KEPT);
        held(&corpus.listings).failed = long_ago;
        looks().await;
        assert_eq!(listed(), 4);

        // The corpus is back: a request finds that out, and the next look goes by it.
        source.fails.store(false, SeqCst);
        looks().await;
        assert_eq!(corpus.public_pages(&asked).await.unwrap().len(), 1);
        let look = corpus.public_pages_as_listed(&asked).await;
        assert_eq!((look.unwrap().len(), listed()), (1, 5));
        assert_eq!(held(&corpus.listings).failed, None);

        // A renewal that fails is not repeated either, and the listing from before serves.
        source.fails.store(true, SeqCst);
        let aged = Instant::now().checked_sub(LISTING_RENEWED).unwrap();
        held(&corpus.listings).kept.as_mut().unwrap().0 = aged;
        for _ in 0..3 {
            let look = corpus.public_pages_as_listed(&asked).await;
            assert_eq!(look.unwrap().len(), 1);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(listed(), 6);
    }

    /// A request went by a listing made while a folder was locked for as long as by any other, so a
    /// page that was back stayed hidden for up to 30 s, also after a sync.
    #[tokio::test]
    async fn a_listing_that_may_lack_pages_serves_requests_only_for_a_moment() {
        use std::sync::atomic::Ordering::SeqCst;
        let kettle = format!("{PUBLIC}It boils.\n");
        let (dir, _) = vault(&[
            ("knowledge/Kettle.md", &kettle),
            ("knowledge/Pot.md", &kettle),
        ]);
        let source = Arc::new(Slow {
            vault: LocalDirectorySource::new(dir.path(), vec!["knowledge".into()]),
            takes: Duration::ZERO,
            fails: Default::default(),
            listed: Default::default(),
            lacks_kettle: true.into(),
            incomplete: Default::default(),
        });
        let corpus = PresentCorpus::new(source.clone());
        let listed = || source.listed.load(SeqCst);
        let aged = |by: Duration| {
            let mut listings = held(&corpus.listings);
            let kept = listings.kept.as_mut().unwrap();
            kept.0 = Instant::now().checked_sub(by).unwrap();
        };
        let asked = names(&["Kettle", "Pot"]);
        // However often it is asked for within the moment, a locked folder is listed once.
        for _ in 0..3 {
            assert_eq!(corpus.public_pages(&asked).await.unwrap().len(), 1);
        }
        assert_eq!(listed(), 1);
        aged(INCOMPLETE_KEPT);
        assert_eq!(corpus.public_pages(&asked).await.unwrap().len(), 1);
        assert_eq!(listed(), 2, "still locked: listed again");

        // Open again. A room, which looks every second, has none made for that.
        source.lacks_kettle.store(false, SeqCst);
        aged(LISTING_RENEWED - Duration::from_secs(1));
        let look = corpus.public_pages_as_listed(&asked).await;
        assert_eq!((look.unwrap().len(), listed()), (1, 2));
        // A person's request does, and then the room goes by it.
        assert_eq!(corpus.public_pages(&asked).await.unwrap().len(), 2);
        let look = corpus.public_pages_as_listed(&asked).await;
        assert_eq!((look.unwrap().len(), listed()), (2, 3));

        // A complete one is kept as long as ever.
        aged(LISTING_KEPT - Duration::from_secs(1));
        assert_eq!(corpus.public_pages(&asked).await.unwrap().len(), 2);
        assert_eq!(listed(), 3);
    }

    #[test]
    fn a_listing_that_takes_long_is_not_made_at_every_request() {
        let secs = Duration::from_secs;
        assert_eq!(serves_requests(true, secs(0)), LISTING_KEPT);
        assert_eq!(serves_requests(true, secs(60)), LISTING_KEPT);
        assert_eq!(serves_requests(false, secs(0)), INCOMPLETE_KEPT);
        assert_eq!(serves_requests(false, secs(2)), secs(20));
        assert_eq!(serves_requests(false, secs(60)), LISTING_KEPT);
        assert_eq!(serves_requests(false, Duration::MAX), LISTING_KEPT);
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
