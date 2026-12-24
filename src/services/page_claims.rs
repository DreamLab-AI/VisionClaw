//! Which file holds a node of the graph when several come out at the same one.
//!
//! Files with one identity (`Ns/Page.md` and the older `Ns___Page.md`), and pages whose names have
//! one slug or one 31-bit hash, share a node id. A `knowledge/` page and its `working/` twin do so
//! on purpose, and the sync has its own rule for them. Between any others the first public one by
//! path holds the node, whatever order the files are read in; the rest are left out of the sync.

use std::collections::BTreeMap;

use crate::services::github_sync_service::is_knowledge_path;

/// A file, as this module needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub path: String,
    pub identity: String,
    pub node: u32,
}

/// The files of one node.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SharedNode {
    /// By path.
    knowledge: Vec<Claim>,
    /// By path.
    others: Vec<Claim>,
}

impl SharedNode {
    /// Files of which only one can hold the node, in the order they come into question.
    pub fn rivals(&self) -> impl Iterator<Item = &[Claim]> {
        let sides = [&self.knowledge, &self.others].into_iter();
        sides.map(Vec::as_slice).filter(|side| side.len() > 1)
    }

    /// The paths to tell the operator about: all, unless they are a page and its twin.
    pub fn to_report(&self) -> Option<Vec<String>> {
        let name = |claim: &Claim| claim.identity.to_lowercase();
        let twins = match (self.knowledge.as_slice(), self.others.as_slice()) {
            ([a], [b]) => name(a) == name(b),
            _ => false,
        };
        let all = self.knowledge.iter().chain(&self.others);
        (!twins).then(|| all.map(|claim| claim.path.clone()).collect())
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
        .filter(|node| node.knowledge.len() + node.others.len() > 1)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claims(files: &[(&str, &str, u32)]) -> Vec<Claim> {
        let claim = |&(path, identity, node): &(&str, &str, u32)| Claim {
            path: path.into(),
            identity: identity.into(),
            node,
        };
        files.iter().map(claim).collect()
    }

    #[test]
    fn a_page_and_its_twin_are_neither_rivals_nor_reported() {
        let nodes = shared_nodes(claims(&[
            ("knowledge/Alpha.md", "Alpha", 1),
            ("working/alpha.md", "alpha", 1),
            ("knowledge/Beta.md", "Beta", 2),
        ]));
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].rivals().count(), 0);
        assert_eq!(nodes[0].to_report(), None);
    }

    #[test]
    fn two_files_of_one_identity_are_rivals_in_path_order() {
        let mut files = claims(&[
            ("knowledge/Ns___Page.md", "Ns/Page", 1),
            ("knowledge/Ns/Page.md", "Ns/Page", 1),
            ("working/Ns/Page.md", "Ns/Page", 1),
        ]);
        let nodes = shared_nodes(files.clone());
        let rivals: Vec<&[Claim]> = nodes[0].rivals().collect();
        assert_eq!(rivals, [[files[1].clone(), files[0].clone()]]);
        assert_eq!(nodes[0].to_report().unwrap().len(), 3);
        files.reverse();
        assert_eq!(shared_nodes(files), nodes, "whatever the order");
    }

    #[test]
    fn different_pages_on_one_node_are_reported_across_the_roots_too() {
        let nodes = shared_nodes(claims(&[
            ("knowledge/C.md", "C", 1),
            ("working/C++.md", "C++", 1),
        ]));
        assert_eq!(nodes[0].rivals().count(), 0, "the knowledge page holds it");
        let paths = ["knowledge/C.md", "working/C++.md"].map(String::from);
        assert_eq!(nodes[0].to_report(), Some(paths.to_vec()));
    }

    #[test]
    fn a_file_listed_twice_is_one_file() {
        let file = ("knowledge/deep/A.md", "A", 1);
        assert_eq!(shared_nodes(claims(&[file, file])), []);
    }
}
