//! May this co-analysis candidate be shown now? One answer for every route and for loading
//! (ADR-2280, points 7 and 9; ADR-2281, point 8).
//!
//! A candidate may be shown while **every** page it names is public to everybody, is in the graph
//! the server holds, and is not on the record of unpublished pages. The pages are those of
//! [`Evidence::named_pages`]: paths, notes and claims name pages too, not only the question.
//!
//! The answer fails closed. Without a graph, with a graph that has no page yet, or without the
//! record there is no answer but a [`SightError`], which a route turns into 503. Neither
//! `PUBKEY_VISIBILITY_FILTER=0` nor who is asking changes anything: a page its owner may see is
//! not public.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use actix::Addr;
use visionclaw_candidate::{Evidence, PageName, Question};
use visionclaw_domain::models::graph::GraphData;
use visionclaw_domain::utils::visibility_filter::{HiddenLinks, NodeVisibility};

use crate::actors::graph_service_supervisor::GraphServiceSupervisor;
use crate::actors::messages::GetGraphData;
use crate::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use crate::services::page_claims::FILE_TOKEN_KEY;
use crate::services::withheld_pages::Withheld;

/// Why nobody can say what may be shown. It never says which page or candidate was asked about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SightError {
    /// The graph did not answer.
    #[error("the graph cannot be read")]
    NoGraph,
    /// The graph holds no page: it is not loaded yet, or it was emptied.
    #[error("the graph has no pages")]
    NoPages,
    /// The record of unpublished pages cannot be read.
    #[error("the record of unpublished pages cannot be read")]
    NoRecord,
    /// Working it out was cut off.
    #[error("what is public could not be worked out")]
    CutOff,
}

/// The pages that are public to everybody at one moment, or those of some pages that are. Take a new
/// one for every request.
pub struct CandidateSight {
    graph: Arc<GraphData>,
    public: HashSet<String>,
}

impl CandidateSight {
    /// Ask the graph the server holds and the record of unpublished pages.
    ///
    /// The graph is asked first. A sync puts a page on the record before it takes it out of the
    /// graph, so a page that is just being withdrawn is missed by neither.
    ///
    /// # Errors
    /// [`SightError`] if one of them cannot answer, or the graph has no page.
    pub async fn now(
        graph: &Addr<GraphServiceSupervisor>,
        record: &SqliteSettingsRepository,
    ) -> Result<Self, SightError> {
        Self::look(graph, record, None).await
    }

    /// The same, asked only about `pages`: any other counts as not public. It is for a room, which
    /// looks again every second, and does not copy the name of every page for it.
    ///
    /// # Errors
    /// As [`Self::now`].
    pub async fn of_pages_now(
        graph: &Addr<GraphServiceSupervisor>,
        record: &SqliteSettingsRepository,
        pages: BTreeSet<PageName>,
    ) -> Result<Self, SightError> {
        Self::look(graph, record, Some(pages)).await
    }

    async fn look(
        graph: &Addr<GraphServiceSupervisor>,
        record: &SqliteSettingsRepository,
        pages: Option<BTreeSet<PageName>>,
    ) -> Result<Self, SightError> {
        let graph = match graph.send(GetGraphData).await {
            Ok(Ok(graph)) => graph,
            _ => return Err(SightError::NoGraph),
        };
        let withheld = record
            .withheld_pages()
            .await
            .map_err(|_| SightError::NoRecord)?;
        // Milliseconds for a large graph, and the thread that asks also sends a room's poses.
        let made = move || Self::of_shared(graph, &withheld, pages.as_ref());
        let made = tokio::task::spawn_blocking(made).await;
        made.map_err(|_| SightError::CutOff)?
    }

    /// The same from a graph and a record at hand.
    ///
    /// Only a node that the sync signed as a file's counts as a page: a node that merely stands
    /// for a link, a class or an agent does not make its name a public page.
    ///
    /// # Errors
    /// [`SightError::NoPages`] if `graph` has no page.
    pub fn of(graph: &GraphData, withheld: &[Withheld]) -> Result<Self, SightError> {
        Self::of_shared(Arc::new(graph.clone()), withheld, None)
    }

    fn of_shared(
        graph: Arc<GraphData>,
        withheld: &[Withheld],
        only: Option<&BTreeSet<PageName>>,
    ) -> Result<Self, SightError> {
        let pages = || {
            let nodes = graph.nodes.iter();
            nodes.filter(|node| node.metadata.contains_key(FILE_TOKEN_KEY))
        };
        if pages().next().is_none() {
            return Err(SightError::NoPages);
        }
        let asked =
            |name: &str| only.is_none_or(|only| only.iter().any(|page| page.as_str() == name));
        // Any node that is not public hides its name, whatever else has the same one.
        let hidden: HashSet<&str> = graph
            .nodes
            .iter()
            .filter(|node| asked(&node.metadata_id))
            .filter(|node| !NodeVisibility::of_node(node).is_public)
            .map(|node| node.metadata_id.as_str())
            .chain(
                withheld
                    .iter()
                    .filter(|row| !row.gone)
                    .filter_map(|row| row.page.identity.as_deref()),
            )
            .collect();
        let public = pages()
            .map(|node| node.metadata_id.as_str())
            .filter(|name| asked(name) && !hidden.contains(name))
            .map(str::to_string)
            .collect();
        Ok(Self { graph, public })
    }

    /// What takes the links to pages that are not public out of a passage, or `None` if no page
    /// is hidden. Works through the whole graph, so ask once for an answer.
    ///
    /// # Errors
    /// [`SightError::CutOff`] if it was not finished.
    pub async fn hidden_links(&self) -> Result<Option<HiddenLinks>, SightError> {
        let graph = self.graph.clone();
        // As in `look`: rooms share this thread.
        let found = move || HiddenLinks::for_caller(&graph, None, true);
        let found = tokio::task::spawn_blocking(found).await;
        found.map_err(|_| SightError::CutOff)
    }

    /// Whether `page` is a page the server knows and everybody may see.
    #[must_use]
    pub fn is_public(&self, page: &PageName) -> bool {
        self.public.contains(page.as_str())
    }

    /// Whether every page that the question or its evidence names is public.
    #[must_use]
    pub fn may_show(&self, question: &Question, evidence: &Evidence) -> bool {
        evidence
            .named_pages(question)
            .iter()
            .all(|page| self.is_public(page))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::withheld_pages::by_path;
    use visionclaw_candidate::{Claim, CounterCode, CounterNote, Relation, RelationName};
    use visionclaw_domain::models::node::Node;

    fn node(name: &str, metadata: &[(&str, &str)]) -> Node {
        let mut node = Node::new(name.to_string());
        node.metadata = metadata
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        node
    }

    fn graph(nodes: Vec<Node>) -> GraphData {
        GraphData {
            nodes,
            ..Default::default()
        }
    }

    fn page(name: &str) -> PageName {
        PageName::new(name).unwrap()
    }

    fn row(path: &str, unread: bool, gone: bool) -> Withheld {
        Withheld {
            page: by_path(path, &["knowledge".into(), "working".into()]),
            unread,
            gone,
        }
    }

    const PUBLIC: &[(&str, &str)] = &[("public", "true"), ("file_token", "t")];

    #[test]
    fn no_page_is_an_error_and_never_an_answer() {
        let link = node("Link", &[("public", "true")]);
        for empty in [graph(vec![]), graph(vec![link])] {
            assert_eq!(
                CandidateSight::of(&empty, &[]).err(),
                Some(SightError::NoPages)
            );
        }
    }

    #[test]
    fn public_means_public_to_everybody_and_a_page_of_the_graph() {
        let graph = graph(vec![
            node("Kettle", PUBLIC),
            node("Mine", &[("owner_pubkey", "ada"), ("file_token", "t")]),
            node("Unmarked", &[("file_token", "t")]),
            node("Only a link", &[("public", "true")]),
            node("Twice", PUBLIC),
            node("Twice", &[("file_token", "u")]),
            node("Withheld", PUBLIC),
            node("Unread", PUBLIC),
            node("Written again", PUBLIC),
        ]);
        let record = [
            row("working/Withheld.md", false, false),
            row("working/Unread.md", true, false),
            row("working/Written again.md", false, true),
        ];
        let sight = CandidateSight::of(&graph, &record).unwrap();
        for shown in ["Kettle", "Written again"] {
            assert!(sight.is_public(&page(shown)), "{shown}");
        }
        for hidden in [
            "Mine",
            "Unmarked",
            "Only a link",
            "Twice",
            "Withheld",
            "Unread",
            "Not there",
            "kettle",
        ] {
            assert!(!sight.is_public(&page(hidden)), "{hidden}");
        }
    }

    /// A room asks about a few pages: the answer about them is the same, and there is none about
    /// another.
    #[test]
    fn asked_about_some_pages_it_says_of_them_what_it_says_of_all() {
        let graph = Arc::new(graph(vec![
            node("Kettle", PUBLIC),
            node("Teapot", PUBLIC),
            node("Twice", PUBLIC),
            node("Twice", &[("file_token", "u")]),
            node("Withheld", PUBLIC),
        ]));
        let record = [row("working/Withheld.md", false, false)];
        let names = ["Kettle", "Twice", "Withheld", "Not there"].map(page);
        let some = BTreeSet::from(names.clone());
        let all = CandidateSight::of_shared(graph.clone(), &record, None).unwrap();
        let few = CandidateSight::of_shared(graph, &record, Some(&some)).unwrap();
        for name in &names {
            assert_eq!(few.is_public(name), all.is_public(name), "{name}");
        }
        assert!(few.is_public(&page("Kettle")));
        assert!(!few.is_public(&page("Teapot")), "not asked about");
        let empty = Arc::new(GraphData::default());
        let none = CandidateSight::of_shared(empty, &record, Some(&some));
        assert_eq!(none.err(), Some(SightError::NoPages));
    }

    #[test]
    fn one_hidden_page_anywhere_hides_the_candidate() {
        let graph = graph(vec![node("Kettle", PUBLIC), node("Teapot", PUBLIC)]);
        let sight = CandidateSight::of(&graph, &[]).unwrap();
        let link =
            |b: &str| Question::missing_link(page("Kettle"), page(b), Relation::Unstated).unwrap();
        let nothing = Evidence::default();
        assert!(sight.may_show(&link("Teapot"), &nothing));
        assert!(!sight.may_show(&link("Hidden"), &nothing));
        let note = Evidence {
            counter: vec![CounterNote {
                code: CounterCode::OneSource,
                pages: vec![page("Hidden")],
            }],
            ..Default::default()
        };
        assert!(!sight.may_show(&link("Teapot"), &note));
        let claim = Claim::Relation {
            subject: page("Teapot"),
            relation: Relation::Directed(RelationName::new("uses").unwrap()),
            object: page("Hidden"),
        };
        let conflict = Question::conflicting_evidence([page("Kettle")], claim).unwrap();
        assert!(!sight.may_show(&conflict, &nothing));
    }
}
