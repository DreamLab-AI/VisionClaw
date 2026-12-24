//! The analytics of each node, by the node's number, as every client gets them (ADR-031 D2).
//!
//! A number can pass to another page when the graph is loaded again
//! ([`crate::actors::node_numbers`]). Values that are there move with their page
//! ([`renumber`]). A run that was under way names nodes by the numbers of the graph it read, so
//! [`publish`] takes its results only while those numbers still hold.

use std::collections::HashMap;
use std::ops::Deref;
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use super::community_labels::{registry, StableRegistry};
use crate::utils::binary_protocol::NodeAnalytics;

pub type SharedNodeAnalytics = Arc<RwLock<NodeAnalyticsTable>>;

/// Read it as a map. Only [`publish`] and [`renumber`] change it.
#[derive(Debug, Default)]
pub struct NodeAnalyticsTable {
    /// `GraphData::numbering` of the graph whose nodes these are.
    numbering: u64,
    of: HashMap<u32, NodeAnalytics>,
}

impl NodeAnalyticsTable {
    /// Taken before a run, it never makes the run's result look newer than it is.
    pub fn numbering(&self) -> u64 {
        self.numbering
    }

    /// Whether results for a graph of this `GraphData::numbering` name the right pages now.
    pub fn is_numbered(&self, numbering: u64) -> bool {
        self.numbering == numbering
    }
}

impl Deref for NodeAnalyticsTable {
    type Target = HashMap<u32, NodeAnalytics>;

    fn deref(&self) -> &Self::Target {
        &self.of
    }
}

impl From<HashMap<u32, NodeAnalytics>> for NodeAnalyticsTable {
    fn from(of: HashMap<u32, NodeAnalytics>) -> Self {
        Self { numbering: 0, of }
    }
}

/// Which page got which number at a load that gave some number to another page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Renumbering {
    /// Counts these loads.
    pub numbering: u64,
    /// Old number to new number of every page that was there before and still is.
    pub moved: HashMap<u32, u32>,
}

/// Write a run's results with `write`, if the graph they were read from has the numbers of now.
/// Whatever else has to change with them belongs into `write` too: no renumbering comes between.
pub fn publish<T>(
    table: &SharedNodeAnalytics,
    numbering: u64,
    write: impl FnOnce(&mut HashMap<u32, NodeAnalytics>) -> T,
) -> Result<T, String> {
    let mut table = table.write().unwrap_or_else(PoisonError::into_inner);
    if !table.is_numbered(numbering) {
        return Err(
            "The graph changed during the run, so its result was dropped. The previous values \
             are unchanged; try again in a moment"
                .to_string(),
        );
    }
    Ok(write(&mut table.of))
}

/// Let the values and the communities in the registry follow their pages. Those of removed pages go.
pub fn renumber(table: &SharedNodeAnalytics, now: &Renumbering) {
    renumber_both(table, registry(), now);
}

fn renumber_both(table: &SharedNodeAnalytics, registry: &Mutex<StableRegistry>, now: &Renumbering) {
    let mut table = table.write().unwrap_or_else(PoisonError::into_inner);
    table.numbering = now.numbering;
    table.of = std::mem::take(&mut table.of)
        .into_iter()
        .filter_map(|(number, values)| Some((*now.moved.get(&number)?, values)))
        .collect();
    registry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .renumber(&now.moved);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn community(community_id: u32) -> NodeAnalytics {
        NodeAnalytics {
            community_id,
            ..Default::default()
        }
    }

    #[test]
    fn values_follow_their_pages_and_older_results_are_refused() {
        let before = (0..3).map(|n| (n, community(n + 10))).collect();
        let table: SharedNodeAnalytics = Arc::new(RwLock::new(HashMap::into(before)));
        // Page 1 is gone and page 2 took its number.
        let now = Renumbering {
            numbering: 1,
            moved: HashMap::from([(0, 0), (2, 1)]),
        };
        renumber(&table, &now);
        let expected = HashMap::from([(0, community(10)), (1, community(12))]);
        assert_eq!(**table.read().unwrap(), expected);

        let late = publish(&table, 0, |of| of.clear());
        assert!(late.unwrap_err().contains("graph changed"));
        assert_eq!(**table.read().unwrap(), expected);
        publish(&table, 1, |of| of.clear()).expect("the numbers of now");
        assert!(table.read().unwrap().is_empty());
    }

    /// The next community search starts from the registry's members, so they move too.
    #[test]
    fn the_last_communities_follow_their_pages() {
        let mut communities = StableRegistry::new();
        let members = [(0, 1), (1, 1), (2, 2)];
        communities.publish(&members, HashMap::from([(1, 1), (2, 2)]));
        // Not the registry of the process: other tests renumber that one.
        let communities = Mutex::new(communities);
        // Page 1 is gone and page 2 took its number.
        let now = Renumbering {
            numbering: 1,
            moved: HashMap::from([(0, 0), (2, 1)]),
        };
        renumber_both(&SharedNodeAnalytics::default(), &communities, &now);
        let groups = communities.lock().unwrap().last_groups_of(&[0, 1, 2]);
        assert_eq!(groups, [1, 2, -1]);
    }
}
