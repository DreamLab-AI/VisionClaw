//! Which files gave a class while they were public. The record lies in the ontology store beside the
//! history, and the history of a class is shown only while every file on it still gives the class
//! ([`visionclaw_adapters::OxigraphOntologyRepository::settle_class_givers`]).
//!
//! A power user may query that store directly, and the nodes in it carry the token of their file. So the record
//! has a keyed hash of the token, and the key stays in the settings database.

use std::collections::{HashMap, HashSet};

use hmac::{Hmac, Mac};
use sha2::Sha256;
use visionclaw_domain::models::{graph::GraphData, node::Node};
use visionclaw_domain::utils::visibility_filter::NodeVisibility;

use crate::adapters::sqlite_settings_repository::SqliteSettingsRepository;
use crate::services::github_sync_service::ONTOLOGY_TYPE_KEY;
use crate::services::page_claims::FILE_TOKEN_KEY;

/// Its place in the sync configuration. It outlives a change of the corpus: without it nobody knows
/// who gave a class.
pub const KEY: &str = "corpus_history_giver_key";

pub struct Givers(Hmac<Sha256>);

impl Givers {
    /// With the key of this settings database, made when it is first needed.
    pub async fn load(settings: &SqliteSettingsRepository) -> Result<Self, String> {
        let failed = |e| format!("The key for the givers of a class: {e}");
        let key = settings
            .sync_config_or_insert(KEY, hex::encode(rand::random::<[u8; 32]>()))
            .await
            .map_err(failed)?;
        let key =
            hex::decode(key).map_err(|e| format!("The key for the givers of a class: {e}"))?;
        let mac = Hmac::new_from_slice(&key).map_err(|e| e.to_string())?;
        Ok(Self(mac))
    }

    /// What the record calls the file with this token.
    pub fn of_token(&self, token: &str) -> String {
        let mut mac = self.0.clone();
        mac.update(token.as_bytes());
        hex::encode(mac.finalize().into_bytes())
    }

    /// The public classes of `graph`, each with what the record calls the files that give it. A node
    /// that no file made speaks for no class.
    pub fn of_public_classes(&self, graph: &GraphData) -> HashMap<String, HashSet<String>> {
        let mut classes: HashMap<String, HashSet<String>> = HashMap::new();
        let gives = |n: &&Node| {
            n.metadata.contains_key(ONTOLOGY_TYPE_KEY) && NodeVisibility::of_node(n).is_public
        };
        for node in graph.nodes.iter().filter(gives) {
            if let Some((iri, token)) = node
                .owl_class_iri
                .clone()
                .zip(node.metadata.get(FILE_TOKEN_KEY))
            {
                let givers = classes.entry(iri).or_default();
                givers.insert(self.of_token(token));
            }
        }
        classes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_nodes_of_a_file_give_a_class() {
        let node = |id: u32, public: &str, token: Option<&str>| {
            let mut node = Node::new_with_id(format!("n{id}"), Some(id));
            node.owl_class_iri = Some("urn:t:Plan".to_string());
            let mut say = |key: &str, value: &str| {
                node.metadata.insert(key.to_string(), value.to_string());
            };
            say(ONTOLOGY_TYPE_KEY, "Class");
            say("public", public);
            if let Some(token) = token {
                say(FILE_TOKEN_KEY, token);
            }
            node
        };
        let givers = Givers(Hmac::new_from_slice(b"a key").unwrap());
        let graph = GraphData {
            nodes: vec![
                node(1, "true", Some("one")),
                node(2, "false", Some("two")),
                node(3, "true", None),
            ],
            ..GraphData::new()
        };
        let classes = givers.of_public_classes(&graph);
        assert_eq!(classes.len(), 1);
        assert_eq!(
            classes["urn:t:Plan"],
            HashSet::from([givers.of_token("one")])
        );
    }
}
