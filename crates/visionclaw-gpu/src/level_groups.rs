//! Nodes grouped by hierarchy level, as `apply_dag_force` reads them.

/// The nodes of each level, side by side.
#[derive(Debug, Clone, PartialEq)]
pub struct LevelGroups {
    /// Indices of the nodes that have a level, sorted by level and then by index.
    pub members: Vec<i32>,
    /// Where each level begins in `members`, and at the end where the last one stops.
    pub start: Vec<i32>,
    /// The level at height 0, half the deepest one: as much hangs above as below.
    pub middle: f32,
}

impl LevelGroups {
    /// Group nodes by `levels`, one entry per node, negative for a node without a level.
    pub fn new(levels: &[i32]) -> Self {
        let deepest = levels.iter().copied().max().unwrap_or(-1).max(0);
        let mut start = vec![0; deepest as usize + 2];
        for &level in levels.iter().filter(|l| **l >= 0) {
            start[level as usize + 1] += 1;
        }
        for level in 1..start.len() {
            start[level] += start[level - 1];
        }
        let mut members: Vec<i32> = (0..levels.len() as i32).collect();
        members.retain(|&i| levels[i as usize] >= 0);
        members.sort_by_key(|&i| levels[i as usize]);
        Self {
            members,
            start,
            middle: deepest as f32 / 2.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nodes_stand_by_level_and_in_order() {
        let g = LevelGroups::new(&[2, -1, 0, 2, 0, 3]);
        assert_eq!(g.members, [2, 4, 0, 3, 5]);
        assert_eq!(g.start, [0, 2, 2, 4, 5], "level 1 is empty");
        assert_eq!(g.middle, 1.5);
    }

    #[test]
    fn a_graph_without_levels_has_no_members() {
        let g = LevelGroups::new(&[-1, -1]);
        assert_eq!((g.members.len(), g.start, g.middle), (0, vec![0, 0], 0.0));
    }
}
