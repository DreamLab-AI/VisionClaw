//! Which file has a node of the graph when several come out at the same one.
//!
//! Files with one identity (`Ns/Page.md` and the older `Ns___Page.md`), and pages whose names have
//! one slug or one 31-bit hash, share a node id. A `knowledge/` page and its `working/` twin do so
//! on purpose, and the sync has its own rule for them. Between any others the file that is stored
//! already keeps the node, and else the first by path gets it, whatever order they are listed in.
//! Only a public file can have it, or a class page that is not public if no file is. The others are
//! left out of the sync.

use std::collections::{BTreeMap, HashMap};

use visionclaw_domain::utils::withheld_names::WithheldPage;

use crate::services::github_sync_service::is_knowledge_path;

/// Node metadata: the token of the file the node was read from (`file_tokens` in the settings
/// store). A node that no file made has none. It is random, so a reader learns nothing from it.
pub const FILE_TOKEN_KEY: &str = "file_token";

/// What a file is as a claimant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Public,
    /// A class page that is not public: it has a node, which visitors do not see.
    HiddenClass,
    /// Held back by its author.
    Private,
    /// The file or its frontmatter cannot be read, so nobody knows what its author wants.
    Unreadable,
}

impl Standing {
    /// `names`, what the record of unpublished pages gets, with a note if nobody knows.
    #[must_use]
    pub fn of_names(self, names: Option<WithheldPage>) -> Option<WithheldPage> {
        names.map(|page| WithheldPage {
            unclear: self == Self::Unreadable,
            ..page
        })
    }
}

/// A file, as this module needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub path: String,
    pub identity: String,
    pub node: u32,
    /// An earlier sync read it. One that gave way is not stored.
    pub stored: bool,
}

/// The files of one node, by path.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SharedNode {
    knowledge: Vec<Claim>,
    others: Vec<Claim>,
}

impl SharedNode {
    pub fn claims(&self) -> impl Iterator<Item = &Claim> {
        self.knowledge.iter().chain(&self.others)
    }

    /// Whether these are only a `knowledge/` page and the note of the same name.
    pub fn is_page_and_twin(&self) -> bool {
        match (self.knowledge.as_slice(), self.others.as_slice()) {
            ([a], [b]) => a.identity.to_lowercase() == b.identity.to_lowercase(),
            _ => false,
        }
    }

    /// The files that another one keeps out. A stored file that cannot be read keeps its claim until
    /// it can be; a new one has none yet. After a listing that may have left files out, no stored
    /// file has to go.
    pub fn giving_way(
        &self,
        standing: &HashMap<&str, Standing>,
        listing_complete: bool,
    ) -> Vec<String> {
        let mut give_way = Vec::new();
        for rivals in [&self.knowledge, &self.others] {
            let after = |claim: &Claim| match standing.get(claim.path.as_str())? {
                Standing::Public => Some(false),
                Standing::Unreadable => claim.stored.then_some(false),
                Standing::HiddenClass => Some(true),
                Standing::Private => None,
            };
            let holder = rivals
                .iter()
                .filter_map(|claim| Some(((after(claim)?, !claim.stored, &claim.path), claim)))
                .min_by_key(|(rank, _)| *rank);
            let Some((_, holder)) = holder else {
                continue;
            };
            let others = rivals.iter().filter(|claim| *claim != holder);
            let leaving = others.filter(|claim| listing_complete || !claim.stored);
            give_way.extend(leaving.map(|claim| claim.path.clone()));
        }
        give_way
    }
}

/// The nodes that more than one file comes out at.
pub fn shared_nodes(claims: impl IntoIterator<Item = Claim>) -> Vec<SharedNode> {
    // By path: base paths can overlap, and then a file is listed twice.
    let by_path: BTreeMap<String, Claim> = claims
        .into_iter()
        .map(|claim| (claim.path.clone(), claim))
        .collect();
    let mut nodes: BTreeMap<u32, SharedNode> = BTreeMap::new();
    for claim in by_path.into_values() {
        let node = nodes.entry(claim.node).or_default();
        match is_knowledge_path(&claim.path) {
            true => node.knowledge.push(claim),
            false => node.others.push(claim),
        }
    }
    nodes
        .into_values()
        .filter(|node| node.claims().nth(1).is_some())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW: bool = false;
    const STORED: bool = true;

    /// The one shared node of these files, all with the node id 1.
    fn shared(files: &[(&str, &str, bool)]) -> SharedNode {
        let claim = |&(path, identity, stored): &(&str, &str, bool)| Claim {
            path: path.into(),
            identity: identity.into(),
            node: 1,
            stored,
        };
        let forward = shared_nodes(files.iter().map(claim));
        let backward = shared_nodes(files.iter().rev().map(claim));
        assert_eq!(forward, backward, "whatever the order");
        forward.into_iter().next().expect("a shared node")
    }

    fn leaving(
        node: &SharedNode,
        private: &[&str],
        unread: &[&str],
        complete: bool,
    ) -> Vec<String> {
        let standing = |claim: &Claim| match claim.path.as_str() {
            path if private.contains(&path) => Standing::Private,
            path if unread.contains(&path) => Standing::Unreadable,
            _ => Standing::Public,
        };
        let standing = node
            .claims()
            .map(|c| (c.path.as_str(), standing(c)))
            .collect();
        node.giving_way(&standing, complete)
    }

    #[test]
    fn a_page_and_its_twin_keep_their_own_rule() {
        let node = shared(&[
            ("knowledge/Alpha.md", "Alpha", NEW),
            ("working/alpha.md", "alpha", NEW),
        ]);
        assert!(node.is_page_and_twin());
        assert!(leaving(&node, &[], &[], true).is_empty());
        let other_page = shared(&[("knowledge/C.md", "C", NEW), ("working/C++.md", "C++", NEW)]);
        assert!(!other_page.is_page_and_twin());
        assert!(leaving(&other_page, &[], &[], true).is_empty());
    }

    #[test]
    fn the_stored_file_keeps_the_node_and_else_the_first_by_path_gets_it() {
        let (a, b) = ("knowledge/Ns/Page.md", "knowledge/Ns___Page.md");
        let node = |a_is, b_is| shared(&[(a, "Ns/Page", a_is), (b, "Ns/Page", b_is)]);
        assert_eq!(leaving(&node(NEW, NEW), &[], &[], true), [b]);
        assert_eq!(leaving(&node(NEW, STORED), &[], &[], true), [a]);
        assert_eq!(leaving(&node(STORED, STORED), &[], &[], true), [b]);
    }

    #[test]
    fn only_a_public_file_can_have_the_node() {
        let (a, b) = ("knowledge/A.md", "knowledge/B.md");
        let node = shared(&[(a, "A", STORED), (b, "B", NEW)]);
        assert_eq!(leaving(&node, &[a], &[], true), [a]);
        assert!(
            leaving(&node, &[a, b], &[], true).is_empty(),
            "both are held back"
        );
        assert_eq!(leaving(&node, &[], &[a], true), [b], "not read: it stays");
        let new = shared(&[(a, "A", NEW), (b, "B", NEW)]);
        assert_eq!(leaving(&new, &[], &[a], true), [a], "it never had a claim");
    }

    #[test]
    fn a_hidden_class_page_comes_after_the_public_files() {
        let (a, b, c) = ("knowledge/A.md", "knowledge/B.md", "knowledge/C.md");
        let node = shared(&[(a, "A", STORED), (b, "B", STORED), (c, "C", NEW)]);
        let leaving = |c_is| {
            let hidden = Standing::HiddenClass;
            node.giving_way(&[(a, hidden), (b, hidden), (c, c_is)].into(), true)
        };
        assert_eq!(leaving(Standing::Public), [a, b]);
        assert_eq!(leaving(Standing::Private), [b, c], "one of them has it");
    }

    #[test]
    fn an_incomplete_listing_removes_nothing_that_is_stored() {
        let (a, b, c) = ("knowledge/A.md", "knowledge/B.md", "knowledge/C.md");
        let node = shared(&[(a, "A", NEW), (b, "B", STORED), (c, "C", STORED)]);
        assert_eq!(
            leaving(&node, &[], &[], false),
            [a],
            "B may be all there is"
        );
        assert_eq!(leaving(&node, &[], &[], true), [a, c]);
    }

    #[test]
    fn a_file_listed_twice_is_one_file() {
        let claim = Claim {
            path: "knowledge/deep/A.md".into(),
            identity: "A".into(),
            node: 1,
            stored: false,
        };
        assert_eq!(shared_nodes([claim.clone(), claim]), []);
    }
}
