//! Which file has a node of the graph when several come out at the same one.
//!
//! Files with one identity (`Ns/Page.md` and the older `Ns___Page.md`), and pages whose names have
//! one slug or one 31-bit hash, share a node id. A `knowledge/` page and its `working/` twin do so
//! on purpose, and the sync has its own rule for them. Between any others the file that is stored
//! already keeps the node, and else the first by path gets it, whatever order they are listed in.
//! Only a public file can have it. The others are left out of the sync.

use std::collections::{BTreeMap, HashMap};

use crate::services::github_sync_service::is_knowledge_path;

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

    /// The files that another one keeps out. `admitted` says of each path whether it is public, or
    /// `None` if it could not be read; nothing takes the place of such a file. After a listing that
    /// may have left files out, no stored file has to go.
    pub fn giving_way(
        &self,
        admitted: &HashMap<&str, Option<bool>>,
        listing_complete: bool,
    ) -> Vec<String> {
        let mut give_way = Vec::new();
        for rivals in [&self.knowledge, &self.others] {
            let may = |claim: &&Claim| admitted.get(claim.path.as_str()) != Some(&Some(false));
            let holder = rivals
                .iter()
                .filter(may)
                .min_by_key(|claim| (!claim.stored, &claim.path));
            let Some(holder) = holder else {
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
        let verdict = |claim: &Claim| match claim.path.as_str() {
            path if private.contains(&path) => Some(false),
            path if unread.contains(&path) => None,
            _ => Some(true),
        };
        let admitted = node
            .claims()
            .map(|c| (c.path.as_str(), verdict(c)))
            .collect();
        node.giving_way(&admitted, complete)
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
