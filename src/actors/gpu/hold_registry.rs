//! Who is holding which node, and which nodes are pinned on purpose.
//!
//! The physics actor used to keep one global map of "pinned" nodes. A drag end left the node in
//! it, so a released node stayed anchored for ever, and two connections touching the same node
//! unpinned each other. This registry keeps the two reasons for a pin apart:
//!
//! * a **hold** is a live grab. It belongs to one holder (a connection) and ends when that holder
//!   lets go, drops off, or times out. The node then rejoins the simulation.
//! * an **explicit pin** is an operator assertion (`nodePin`). It survives any number of holds
//!   and is cleared only by an explicit unpin.
//!
//! A node is pinned on the GPU while it has either. Positions are display-space, exactly as
//! clients sent them. The type is pure bookkeeping, with no actor or GPU, so every rule here is
//! unit-tested without a device.
//!
//! Two clients grabbing the same node: the first keeps it until its hold ends (ADR-2169 item 15).
//! The other's hold is refused, and its release does not count, so nobody can take a node out of
//! another's hand or free it. An explicit pin does not move a held node either.

use glam::Vec3;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// What a release did to the node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Release {
    /// The node was not held, or another holder owns it now. Nothing changed.
    Ignored,
    /// The hold ended and nothing else pins the node: it rejoins the simulation.
    Rejoined,
    /// The hold ended but the node carries an explicit pin: it stays anchored where it was dropped.
    KeptPinned,
}

/// What asking for a hold did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    /// The holder has the node, and it is new in the hand or has moved.
    Changed,
    /// Nothing changed: the node is where the holder has it already, or is gone.
    Unchanged,
    /// Another holder has the node and keeps it.
    Refused,
}

/// Holds and explicit pins, with the effective pinned positions derived from both.
#[derive(Debug, Default, Clone)]
pub struct HoldRegistry {
    /// node → holder id, for live grabs.
    held: HashMap<u32, u64>,
    /// Nodes pinned by an explicit `nodePin`.
    explicit: HashSet<u32>,
    /// Effective pinned position of every node that is held or explicitly pinned.
    positions: HashMap<u32, Vec3>,
    /// When each held node was last written. A hold nobody refreshes is expired by [`expire`],
    /// so a hold whose release was lost or overtaken cannot stay for ever.
    ///
    /// [`expire`]: HoldRegistry::expire
    touched: HashMap<u32, Instant>,
    /// Numbers a holder still uses for nodes that got another number while in its hand: its client
    /// goes on sending the old one until it has read the new graph.
    former: HashMap<(u64, u32), Former>,
}

/// What a holder's old number stands for now.
#[derive(Debug, Clone, Copy)]
struct Former {
    /// The node's number, or `None` when the node is gone.
    now: Option<u32>,
    /// When the holder last used the old number.
    used: Instant,
}

impl HoldRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Hold `node` at `pos` for `holder`, unless another holder has it.
    pub fn hold(&mut self, holder: u64, node: u32, pos: [f32; 3], now: Instant) -> Hold {
        let node = match self.former.get_mut(&(holder, node)) {
            Some(former) => {
                former.used = now;
                match former.now {
                    Some(node) => node,
                    None => return Hold::Unchanged,
                }
            }
            None => node,
        };
        let owner = self.held.get(&node).copied();
        if owner.is_some_and(|owner| owner != holder) {
            return Hold::Refused;
        }
        let v = Vec3::from(pos);
        self.touched.insert(node, now);
        self.held.insert(node, holder);
        let moved = self.positions.insert(node, v) != Some(v);
        match owner.is_none() || moved {
            true => Hold::Changed,
            false => Hold::Unchanged,
        }
    }

    /// The number that the node `holder` calls `node` has now.
    pub fn current(&self, holder: u64, node: u32) -> u32 {
        let former = self.former.get(&(holder, node));
        former.and_then(|former| former.now).unwrap_or(node)
    }

    /// End `holder`'s grab on `node`.
    pub fn release(&mut self, holder: u64, node: u32) -> Release {
        match self.former.remove(&(holder, node)) {
            Some(Former { now: None, .. }) => Release::Ignored,
            Some(Former {
                now: Some(node), ..
            }) => self.end(holder, node),
            None => self.end(holder, node),
        }
    }

    /// End `holder`'s grab on the node that has the number `node` now.
    fn end(&mut self, holder: u64, node: u32) -> Release {
        if self.held.get(&node) != Some(&holder) {
            return Release::Ignored;
        }
        self.held.remove(&node);
        self.touched.remove(&node);
        if self.explicit.contains(&node) {
            Release::KeptPinned
        } else {
            self.positions.remove(&node);
            Release::Rejoined
        }
    }

    /// End every grab `holder` owns (disconnect or timeout). Returns each node with its outcome.
    pub fn release_holder(&mut self, holder: u64) -> Vec<(u32, Release)> {
        let owned: Vec<u32> = self
            .held
            .iter()
            .filter(|(_, h)| **h == holder)
            .map(|(n, _)| *n)
            .collect();
        self.former.retain(|(h, _), _| *h != holder);
        owned
            .into_iter()
            .map(|n| (n, self.end(holder, n)))
            .collect()
    }

    /// Release every hold not written for longer than `max_age`. This is the backstop for a
    /// release that never arrives or arrives before the hold it ends (the two travel as separate
    /// futures); the connection's own timeout normally gets there first. Returns each node freed.
    pub fn expire(&mut self, now: Instant, max_age: Duration) -> Vec<(u32, u64, Release)> {
        let stale: Vec<(u32, u64)> = self
            .held
            .iter()
            .filter(|(n, _)| {
                self.touched
                    .get(n)
                    .is_none_or(|t| now.saturating_duration_since(*t) > max_age)
            })
            .map(|(n, h)| (*n, *h))
            .collect();
        self.former
            .retain(|_, f| now.saturating_duration_since(f.used) <= max_age);
        stale
            .into_iter()
            .map(|(n, h)| (n, h, self.end(h, n)))
            .collect()
    }

    /// Pin `node` explicitly at `pos`. A held node stays in the hand, and the pin keeps it where it
    /// is dropped. Returns true when the pinned set or position changed.
    pub fn pin(&mut self, node: u32, pos: [f32; 3]) -> bool {
        let v = Vec3::from(pos);
        let newly = self.explicit.insert(node);
        if self.held.contains_key(&node) {
            return newly;
        }
        let moved = self.positions.insert(node, v) != Some(v);
        newly || moved
    }

    /// Clear the explicit pin on `node`. A node that is still held stays pinned for its holder.
    /// Returns true when the node left the pinned set.
    pub fn unpin(&mut self, node: u32) -> bool {
        let had = self.explicit.remove(&node);
        if had && !self.held.contains_key(&node) {
            self.positions.remove(&node);
            return true;
        }
        false
    }

    /// The graph was replaced and its nodes have new numbers. What is held or pinned follows its
    /// node; the holds and pins of nodes that are gone end. A holder may go on using the numbers it
    /// knows for what it has in hand, until it lets go.
    pub fn renumber(&mut self, new_number: &HashMap<u32, u32>, now: Instant) {
        // What a holder has already under an older number: its client uses that one, and never the
        // numbers in between, which are other nodes to it.
        let known: HashSet<(u64, u32)> = self
            .former
            .iter()
            .filter_map(|((holder, _), former)| Some((*holder, former.now?)))
            .collect();
        for former in self.former.values_mut() {
            former.now = former.now.and_then(|node| new_number.get(&node).copied());
        }
        for (node, holder) in &self.held {
            if known.contains(&(*holder, *node)) {
                continue;
            }
            self.former.entry((*holder, *node)).or_insert(Former {
                now: new_number.get(node).copied(),
                used: self.touched.get(node).copied().unwrap_or(now),
            });
        }
        fn follow<V>(old: &mut HashMap<u32, V>, new_number: &HashMap<u32, u32>) {
            *old = std::mem::take(old)
                .into_iter()
                .filter_map(|(node, v)| Some((*new_number.get(&node)?, v)))
                .collect();
        }
        follow(&mut self.held, new_number);
        follow(&mut self.positions, new_number);
        follow(&mut self.touched, new_number);
        self.explicit = self
            .explicit
            .iter()
            .filter_map(|node| new_number.get(node).copied())
            .collect();
    }

    /// True while any connection holds a node.
    pub fn any_held(&self) -> bool {
        !self.held.is_empty()
    }

    /// Number of nodes currently held.
    pub fn held_count(&self) -> usize {
        self.held.len()
    }

    /// The holder that owns `node`, if it is held.
    pub fn holder_of(&self, node: u32) -> Option<u64> {
        self.held.get(&node).copied()
    }

    /// True when `node` carries an explicit pin.
    pub fn is_explicit(&self, node: u32) -> bool {
        self.explicit.contains(&node)
    }

    /// The effective pinned positions (held and explicit).
    pub fn positions(&self) -> &HashMap<u32, Vec3> {
        &self.positions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u64 = 1;
    const B: u64 = 2;
    fn t() -> Instant {
        Instant::now()
    }

    #[test]
    fn a_released_hold_rejoins_the_simulation() {
        let mut r = HoldRegistry::new();
        assert_eq!(r.hold(A, 7, [1.0, 2.0, 3.0], t()), Hold::Changed);
        assert!(r.positions().contains_key(&7));
        assert_eq!(r.release(A, 7), Release::Rejoined);
        assert!(
            r.positions().is_empty(),
            "a released node must not stay pinned"
        );
        assert!(!r.any_held());
    }

    #[test]
    fn an_explicit_pin_survives_a_drag_that_started_after_it() {
        let mut r = HoldRegistry::new();
        r.pin(7, [0.0, 0.0, 0.0]);
        r.hold(A, 7, [5.0, 5.0, 5.0], t());
        assert_eq!(r.release(A, 7), Release::KeptPinned);
        assert_eq!(
            r.positions().get(&7),
            Some(&Vec3::new(5.0, 5.0, 5.0)),
            "anchored where it was dropped"
        );
        assert!(r.is_explicit(7));
    }

    #[test]
    fn an_explicit_pin_made_during_a_drag_survives_its_release() {
        let mut r = HoldRegistry::new();
        r.hold(A, 7, [1.0, 1.0, 1.0], t());
        assert!(r.pin(7, [2.0, 2.0, 2.0]));
        assert_eq!(r.release(A, 7), Release::KeptPinned);
        assert_eq!(
            r.positions().get(&7),
            Some(&Vec3::splat(1.0)),
            "nobody's pin moves a node that is in a hand"
        );
    }

    #[test]
    fn an_explicit_unpin_during_a_hold_keeps_the_hold_and_frees_the_node_on_release() {
        let mut r = HoldRegistry::new();
        r.pin(7, [0.0; 3]);
        r.hold(A, 7, [1.0; 3], t());
        assert!(!r.unpin(7), "still held, so it stays in the pinned set");
        assert_eq!(r.release(A, 7), Release::Rejoined);
        assert!(r.positions().is_empty());
    }

    #[test]
    fn unpin_frees_a_node_that_is_not_held() {
        let mut r = HoldRegistry::new();
        r.pin(7, [0.0; 3]);
        assert!(r.unpin(7));
        assert!(r.positions().is_empty());
        assert!(!r.unpin(7), "a second unpin changes nothing");
    }

    #[test]
    fn one_connection_can_hold_two_nodes_at_once() {
        let mut r = HoldRegistry::new();
        r.hold(A, 1, [1.0; 3], t());
        r.hold(A, 2, [2.0; 3], t());
        assert_eq!(r.held_count(), 2);
        assert_eq!(r.release(A, 1), Release::Rejoined);
        assert!(r.any_held(), "the other hand still holds");
        assert!(r.positions().contains_key(&2));
    }

    #[test]
    fn two_connections_hold_two_nodes_independently() {
        let mut r = HoldRegistry::new();
        r.hold(A, 1, [1.0; 3], t());
        r.hold(B, 2, [2.0; 3], t());
        assert_eq!(r.holder_of(1), Some(A));
        assert_eq!(r.holder_of(2), Some(B));
        r.release_holder(A);
        assert!(!r.positions().contains_key(&1));
        assert!(r.positions().contains_key(&2), "B's hold is untouched");
    }

    #[test]
    fn the_first_keeps_a_node_that_two_connections_grab() {
        let mut r = HoldRegistry::new();
        r.hold(A, 9, [1.0; 3], t());
        for _ in 0..3 {
            assert_eq!(r.hold(B, 9, [8.0; 3], t()), Hold::Refused);
        }
        assert_eq!(r.holder_of(9), Some(A));
        assert_eq!(r.positions().get(&9), Some(&Vec3::splat(1.0)));
        assert_eq!(r.release(B, 9), Release::Ignored, "B never had it");
        assert_eq!(r.release_holder(B), vec![]);
        assert_eq!(r.hold(A, 9, [2.0; 3], t()), Hold::Changed, "A goes on");
        assert_eq!(r.release(A, 9), Release::Rejoined);
        assert_eq!(r.hold(B, 9, [8.0; 3], t()), Hold::Changed, "it is free now");
    }

    /// However the first hold ends, the node is free for the next hand; a refused one does not
    /// keep it alive.
    #[test]
    fn a_node_is_free_when_its_holder_is_gone_or_silent() {
        let t0 = t();
        let late = t0 + Duration::from_secs(6);
        let mut r = HoldRegistry::new();
        r.hold(A, 9, [1.0; 3], t0);
        assert_eq!(r.hold(B, 9, [8.0; 3], late), Hold::Refused);
        r.expire(late, Duration::from_secs(5));
        assert_eq!(r.hold(B, 9, [8.0; 3], late), Hold::Changed);
        r.release_holder(B);
        assert_eq!(r.hold(A, 9, [1.0; 3], late), Hold::Changed);
    }

    #[test]
    fn disconnect_releases_only_what_the_connection_owned() {
        let mut r = HoldRegistry::new();
        r.pin(3, [0.0; 3]);
        r.hold(A, 3, [1.0; 3], t());
        r.hold(A, 4, [1.0; 3], t());
        r.hold(B, 5, [1.0; 3], t());
        let mut out = r.release_holder(A);
        out.sort_by_key(|(n, _)| *n);
        assert_eq!(out, vec![(3, Release::KeptPinned), (4, Release::Rejoined)]);
        assert!(r.positions().contains_key(&3) && r.positions().contains_key(&5));
        assert!(!r.positions().contains_key(&4));
    }

    #[test]
    fn re_sending_the_same_hold_reports_no_change() {
        let mut r = HoldRegistry::new();
        assert_eq!(r.hold(A, 1, [1.0; 3], t()), Hold::Changed);
        assert_eq!(r.hold(A, 1, [1.0; 3], t()), Hold::Unchanged);
        assert_eq!(r.hold(A, 1, [1.5; 3], t()), Hold::Changed, "it moved");
    }

    #[test]
    fn releasing_a_node_nobody_holds_is_ignored() {
        let mut r = HoldRegistry::new();
        assert_eq!(r.release(A, 1), Release::Ignored);
    }

    #[test]
    fn a_hold_nobody_refreshes_expires_and_the_node_rejoins() {
        let mut r = HoldRegistry::new();
        let t0 = Instant::now();
        r.hold(A, 1, [1.0; 3], t0);
        r.hold(B, 2, [2.0; 3], t0 + Duration::from_secs(4));
        let out = r.expire(t0 + Duration::from_secs(6), Duration::from_secs(5));
        assert_eq!(
            out,
            vec![(1, A, Release::Rejoined)],
            "only the stale hold goes"
        );
        assert!(!r.positions().contains_key(&1));
        assert!(r.positions().contains_key(&2), "the fresh hold stays");
    }

    #[test]
    fn an_expired_hold_leaves_an_explicit_pin_in_place() {
        let mut r = HoldRegistry::new();
        let t0 = Instant::now();
        r.pin(3, [0.0; 3]);
        r.hold(A, 3, [1.0; 3], t0);
        let out = r.expire(t0 + Duration::from_secs(10), Duration::from_secs(5));
        assert_eq!(out, vec![(3, A, Release::KeptPinned)]);
        assert!(r.positions().contains_key(&3));
    }

    #[test]
    fn a_refreshed_hold_does_not_expire() {
        let mut r = HoldRegistry::new();
        let t0 = Instant::now();
        r.hold(A, 1, [1.0; 3], t0);
        r.hold(A, 1, [1.5; 3], t0 + Duration::from_secs(4));
        assert!(r
            .expire(t0 + Duration::from_secs(8), Duration::from_secs(5))
            .is_empty());
    }

    /// The numbers of a new graph, from pairs (old, new).
    fn numbers(pairs: &[(u32, u32)]) -> HashMap<u32, u32> {
        pairs.iter().copied().collect()
    }

    #[test]
    fn a_hand_that_uses_the_old_number_still_moves_and_drops_its_node() {
        let mut r = HoldRegistry::new();
        r.hold(A, 5, [1.0; 3], t());
        r.renumber(&numbers(&[(5, 6), (4, 5)]), t());
        assert_eq!(r.hold(A, 5, [2.0; 3], t()), Hold::Changed);
        assert_eq!(r.positions(), &HashMap::from([(6, Vec3::splat(2.0))]));

        r.renumber(&numbers(&[(6, 8), (5, 7)]), t());
        r.hold(A, 5, [3.0; 3], t());
        assert_eq!(r.positions(), &HashMap::from([(8, Vec3::splat(3.0))]));
        assert_eq!(r.release(A, 5), Release::Rejoined);
        assert!(r.positions().is_empty());

        r.hold(A, 5, [4.0; 3], t());
        assert_eq!(r.holder_of(5), Some(A), "a new grab means the new number");
    }

    #[test]
    fn two_hands_whose_nodes_swap_numbers_keep_their_own_node() {
        let mut r = HoldRegistry::new();
        r.hold(A, 1, [1.0; 3], t());
        r.hold(B, 2, [2.0; 3], t());
        r.renumber(&numbers(&[(1, 2), (2, 1)]), t());
        r.hold(A, 1, [3.0; 3], t());
        r.hold(B, 2, [4.0; 3], t());
        assert_eq!((r.holder_of(2), r.holder_of(1)), (Some(A), Some(B)));
        assert_eq!(r.positions()[&2], Vec3::splat(3.0));
        assert_eq!(r.positions()[&1], Vec3::splat(4.0));
        assert_eq!(r.release_holder(A), vec![(2, Release::Rejoined)]);
        assert_eq!(r.holder_of(1), Some(B));
    }

    #[test]
    fn a_hand_whose_node_is_gone_moves_nothing_else() {
        let mut r = HoldRegistry::new();
        r.hold(A, 5, [1.0; 3], t());
        r.renumber(&numbers(&[(6, 5)]), t());
        assert_eq!(r.hold(A, 5, [2.0; 3], t()), Hold::Unchanged);
        assert!(!r.any_held() && r.positions().is_empty());
        r.hold(B, 5, [3.0; 3], t());
        assert_eq!(r.release(A, 5), Release::Ignored);
        assert_eq!(r.holder_of(5), Some(B));
    }

    #[test]
    fn an_old_number_nobody_uses_any_more_is_forgotten() {
        let mut r = HoldRegistry::new();
        let t0 = Instant::now();
        let later = t0 + Duration::from_secs(4);
        r.hold(A, 5, [1.0; 3], t0);
        r.renumber(&numbers(&[(5, 6)]), t0);
        r.hold(A, 5, [2.0; 3], later);
        let at_7 = t0 + Duration::from_secs(7);
        assert!(r.expire(at_7, Duration::from_secs(5)).is_empty(), "in use");
        assert_eq!(
            r.expire(later + Duration::from_secs(6), Duration::from_secs(5)),
            vec![(6, A, Release::Rejoined)]
        );
        r.hold(A, 5, [3.0; 3], later);
        assert_eq!(r.holder_of(5), Some(A));
    }

    /// Two graph changes under one hold: the number in between never was this holder's. After
    /// letting go, its next grab of the node that has that number moves that node.
    #[test]
    fn letting_go_ends_every_old_number_of_that_node() {
        let mut r = HoldRegistry::new();
        r.hold(A, 5, [1.0; 3], t());
        r.renumber(&numbers(&[(5, 6), (8, 8)]), t()); // X: 5 -> 6
        r.renumber(&numbers(&[(6, 7), (8, 6)]), t()); // X: 6 -> 7, Y: -> 6
        assert_eq!(r.release(A, 5), Release::Rejoined);
        r.hold(A, 6, [2.0; 3], t()); // a new grab of Y by its current number
        assert_eq!(r.holder_of(6), Some(A), "Y is in the hand");
        assert_eq!(r.holder_of(7), None, "X stays dropped");
    }

    /// The same with the other hand, while the first still holds.
    #[test]
    fn the_other_hand_gets_the_node_it_reaches_for() {
        let mut r = HoldRegistry::new();
        r.hold(A, 5, [1.0; 3], t());
        r.renumber(&numbers(&[(5, 6), (8, 8)]), t());
        r.renumber(&numbers(&[(6, 7), (8, 6)]), t());
        r.hold(A, 6, [9.0; 3], t()); // second hand, Y
        assert_eq!(r.positions()[&7], Vec3::splat(1.0), "X has not moved");
        assert_eq!(r.holder_of(6), Some(A));
    }

    /// A disconnect forgets that connection's old numbers, and only that one's.
    #[test]
    fn a_disconnect_forgets_that_holders_old_numbers_only() {
        let mut r = HoldRegistry::new();
        r.hold(A, 1, [1.0; 3], t());
        r.hold(B, 2, [2.0; 3], t());
        r.renumber(&numbers(&[(1, 11), (2, 12)]), t());
        r.release_holder(A);
        assert_eq!(r.former.len(), 1);
        r.hold(A, 1, [3.0; 3], t());
        assert_eq!(r.holder_of(1), Some(A), "A's number means itself again");
        r.hold(B, 2, [4.0; 3], t());
        assert_eq!(r.positions()[&12], Vec3::splat(4.0));
    }

    /// The timeout clock of a hold goes with the node to its new number.
    #[test]
    fn a_hold_keeps_its_age_through_a_renumbering() {
        let mut r = HoldRegistry::new();
        let t0 = Instant::now();
        r.hold(A, 5, [1.0; 3], t0);
        r.renumber(&numbers(&[(5, 6)]), t0 + Duration::from_secs(4));
        assert!(
            r.expire(t0 + Duration::from_millis(4500), Duration::from_secs(5))
                .is_empty(),
            "not yet due"
        );
        assert_eq!(
            r.expire(t0 + Duration::from_secs(6), Duration::from_secs(5)),
            vec![(6, A, Release::Rejoined)]
        );
        assert!(
            r.former.is_empty(),
            "and the old number is forgotten with it"
        );
    }

    /// A pin that is also held stays a pin under its new number.
    #[test]
    fn a_pinned_and_held_node_stays_pinned_after_the_old_number_drops_it() {
        let mut r = HoldRegistry::new();
        r.pin(5, [1.0; 3]);
        r.hold(A, 5, [2.0; 3], t());
        r.renumber(&numbers(&[(5, 6)]), t());
        assert_eq!(r.release(A, 5), Release::KeptPinned);
        assert!(r.is_explicit(6) && !r.is_explicit(5));
        assert_eq!(r.positions(), &HashMap::from([(6, Vec3::splat(2.0))]));
    }

    /// A hand that goes on using its old number keeps that number alive.
    #[test]
    fn an_old_number_in_use_outlives_its_first_window() {
        let mut r = HoldRegistry::new();
        let t0 = Instant::now();
        r.hold(A, 5, [1.0; 3], t0);
        r.renumber(&numbers(&[(5, 6)]), t0);
        r.hold(A, 5, [2.0; 3], t0 + Duration::from_secs(4));
        assert!(r
            .expire(t0 + Duration::from_secs(7), Duration::from_secs(5))
            .is_empty());
        r.hold(A, 5, [3.0; 3], t0 + Duration::from_secs(7));
        assert_eq!(r.holder_of(6), Some(A));
        assert_eq!(r.holder_of(5), None);
    }

    /// Two hands on neighbouring numbers, two changes. The second hand's number stays
    /// its own when the first node passes through it.
    #[test]
    fn a_number_one_hand_uses_is_not_taken_over_by_the_other_hands_node() {
        let mut r = HoldRegistry::new();
        r.hold(A, 1, [1.0; 3], t());
        r.hold(A, 2, [2.0; 3], t());
        r.renumber(&numbers(&[(1, 2), (2, 3)]), t());
        r.renumber(&numbers(&[(2, 3), (3, 4)]), t());
        r.hold(A, 2, [9.0; 3], t());
        assert_eq!(r.positions()[&4], Vec3::splat(9.0));
        assert_eq!(r.positions()[&3], Vec3::splat(1.0));
    }
}
