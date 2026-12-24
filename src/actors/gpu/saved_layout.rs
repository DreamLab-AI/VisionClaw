//! The layout on disk (ADR-2252), so that a restart shows the graph where it was.
//!
//! One JSON file, `saved-layout.json` in the data directory: the engine's own positions (not the
//! display projection of them) by `metadata_id`, the identity that outlives a reload. It is a cache
//! of an arrangement: a missing, damaged or foreign file means the graph is laid out again.

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use glam::Vec3;
use serde::{Deserialize, Serialize};
use visionclaw_domain::models::node::Node;

const FILE_NAME: &str = "saved-layout.json";
const VERSION: u32 = 1;
/// Farther out than any bounds setting reaches: not a position a layout produced.
const MAX_COORDINATE: f32 = 1.0e5;
/// How far a node must move before the file is written again, in graph units.
const RESAVE_DISTANCE: f32 = 0.5;
/// Distance from its neighbours at which a new node is placed.
const NEIGHBOUR_OFFSET: f32 = 12.0;

/// Positions by identity. Nodes that share an identity are matched in graph order.
pub(crate) type Places = HashMap<String, VecDeque<Vec3>>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedLayout {
    version: u32,
    /// Physics was off and the layout finished. Otherwise it is only a good start.
    pub frozen: bool,
    nodes: Vec<(String, [f32; 3])>,
}

impl SavedLayout {
    /// `positions` in the order of `nodes`. `None` if they do not belong together or a position
    /// is not usable, as after a divergence.
    pub(crate) fn capture(nodes: &[Node], positions: &[Vec3], frozen: bool) -> Option<Self> {
        if nodes.is_empty() || nodes.len() != positions.len() {
            return None;
        }
        if !positions.iter().all(usable) {
            return None;
        }
        Some(Self {
            version: VERSION,
            frozen,
            nodes: nodes
                .iter()
                .zip(positions)
                .map(|(n, p)| (n.metadata_id.clone(), p.to_array()))
                .collect(),
        })
    }

    /// Whether writing `self` over `old` would change anything a user could see.
    pub(crate) fn differs_from(&self, old: &Self) -> bool {
        self.frozen != old.frozen
            || self.nodes.len() != old.nodes.len()
            || self.nodes.iter().zip(&old.nodes).any(|(a, b)| {
                a.0 != b.0
                    || Vec3::from(a.1).distance_squared(Vec3::from(b.1))
                        > RESAVE_DISTANCE * RESAVE_DISTANCE
            })
    }

    pub(crate) fn places(&self) -> Places {
        let mut places = Places::new();
        for (id, p) in &self.nodes {
            if !id.is_empty() {
                places.entry(id.clone()).or_default().push_back((*p).into());
            }
        }
        places
    }
}

fn usable(p: &Vec3) -> bool {
    p.is_finite() && p.abs().max_element() <= MAX_COORDINATE
}

/// The file the server uses.
#[cfg(not(test))]
pub(crate) fn default_path() -> Option<PathBuf> {
    let dir = std::env::var("DATA_DIR").unwrap_or_else(|_| "./data".to_string());
    Some(Path::new(&dir).join(FILE_NAME))
}

#[cfg(test)]
thread_local! {
    /// The data directory of the test on this thread. Without one its actors keep no layout.
    pub(crate) static TEST_DATA_DIR: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn default_path() -> Option<PathBuf> {
    TEST_DATA_DIR.with_borrow(|dir| dir.as_ref().map(|d| d.join(FILE_NAME)))
}

/// `Ok(None)`: nothing was saved. Errors never name a node.
pub(crate) fn read(path: &Path) -> io::Result<Option<SavedLayout>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let bad = |why: &str| io::Error::new(io::ErrorKind::InvalidData, why.to_string());
    let saved: SavedLayout =
        serde_json::from_slice(&bytes).map_err(|_| bad("not a saved layout"))?;
    if saved.version != VERSION {
        return Err(bad("written by another version"));
    }
    if !saved.nodes.iter().all(|(_, p)| usable(&(*p).into())) {
        return Err(bad("a position is not usable"));
    }
    Ok(Some(saved))
}

/// Replace the file in one step, so that a crash leaves the old layout or the new one.
pub(crate) fn write(path: &Path, layout: &SavedLayout) -> io::Result<()> {
    let part = part_of(path);
    let written = File::create(&part)
        .and_then(|mut file| {
            file.write_all(&serde_json::to_vec(layout)?)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&part, path));
    if written.is_err() {
        // It names pages; the write that failed is the error to report.
        let _ = remove_if_there(&part);
    }
    written
}

/// Remove the layout, and what a crash during `write` may have left of it.
pub(crate) fn remove(path: &Path) -> io::Result<()> {
    let part = remove_if_there(&part_of(path));
    remove_if_there(path).and(part)
}

fn part_of(path: &Path) -> PathBuf {
    path.with_extension("json.part")
}

fn remove_if_there(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Put every node that has no place (`placed` false) beside those of its neighbours that have one,
/// then beside the nodes placed so. A node with no way to a placed one keeps its position.
pub(crate) fn place_beside_neighbours(
    neighbours: &[Vec<usize>],
    placed: &mut [bool],
    positions: &mut [Vec3],
) {
    loop {
        let found: Vec<(usize, Vec3)> = (0..placed.len())
            .filter(|&i| !placed[i])
            .filter_map(|i| {
                let near: Vec<Vec3> = neighbours[i]
                    .iter()
                    .filter(|&&n| placed[n])
                    .map(|&n| positions[n])
                    .collect();
                let mean = near.iter().sum::<Vec3>() / near.len() as f32;
                // Golden-angle directions keep the new neighbours of one node apart.
                let turn = i as f32 * 2.399_963;
                let z = 1.0 - 2.0 * ((i as f32 * 0.618_034).fract());
                let ring = (1.0 - z * z).max(0.0).sqrt();
                let out = Vec3::new(ring * turn.cos(), ring * turn.sin(), z);
                (!near.is_empty()).then_some((i, mean + out * NEIGHBOUR_OFFSET))
            })
            .collect();
        if found.is_empty() {
            return;
        }
        for (i, p) in found {
            positions[i] = p;
            placed[i] = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes(names: &[&str]) -> Vec<Node> {
        names
            .iter()
            .map(|n| Node::new_with_id((*n).to_string(), None))
            .collect()
    }

    fn at(x: f32) -> Vec3 {
        Vec3::new(x, -x, 0.5)
    }

    #[test]
    fn a_layout_comes_back_as_it_was_and_twins_keep_their_order() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        assert_eq!(read(&path).unwrap(), None, "nothing saved yet");
        let saved = SavedLayout::capture(
            &nodes(&["a", "twin", "twin"]),
            &[at(1.0), at(2.0), at(3.0)],
            true,
        )
        .unwrap();
        write(&path, &saved).unwrap();
        let back = read(&path).unwrap().unwrap();
        assert_eq!(back, saved);
        assert_eq!(back.places()["twin"], VecDeque::from([at(2.0), at(3.0)]));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
        remove(&path).unwrap();
        remove(&path).unwrap();
        assert_eq!(read(&path).unwrap(), None);
    }

    /// Review: a crash or a full disk during `write` leaves the part file, which names every page.
    /// A reset, the one way this module has to discard the layout, must take it too.
    #[test]
    fn removing_the_layout_leaves_no_copy_of_the_names() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(path.with_extension("json.part"), "[\"a private page\"").unwrap();
        remove(&path).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    /// A write that fails leaves the layout that was there, and nothing beside it.
    #[test]
    fn a_failed_write_keeps_the_old_layout() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let save = |x: f32| SavedLayout::capture(&nodes(&["a"]), &[at(x)], true).unwrap();
        write(&path, &save(1.0)).unwrap();
        std::fs::create_dir(part_of(&path)).unwrap();
        assert!(write(&path, &save(2.0)).is_err());
        assert_eq!(read(&path).unwrap(), Some(save(1.0)));
    }

    #[test]
    fn a_file_that_cannot_be_trusted_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        for text in [
            "",
            "{\"version\":1,\"frozen\":true,\"nodes\":[[\"secret\",[0.0,0.0",
            "{\"version\":2,\"frozen\":true,\"nodes\":[]}",
            "{\"version\":1,\"frozen\":true,\"nodes\":[[\"secret\",[0.0,0.0,2e6]]]}",
            "{\"version\":1,\"frozen\":true,\"nodes\":[[\"secret\",[0.0,0.0,1e39]]]}",
        ] {
            std::fs::write(&path, text).unwrap();
            let e = read(&path).unwrap_err().to_string();
            assert!(!e.contains("secret"), "{e}");
        }
    }

    #[test]
    fn a_diverged_or_mismatched_frame_is_not_saved() {
        let n = nodes(&["a", "b"]);
        for bad in [f32::NAN, f32::INFINITY, 2.0 * MAX_COORDINATE] {
            assert!(SavedLayout::capture(&n, &[at(1.0), Vec3::X * bad], true).is_none());
        }
        assert!(SavedLayout::capture(&n, &[at(1.0)], true).is_none());
        assert!(SavedLayout::capture(&[], &[], true).is_none());
    }

    #[test]
    fn it_is_written_again_only_for_a_visible_change() {
        let n = nodes(&["a", "b"]);
        let save = |x: f32, frozen| SavedLayout::capture(&n, &[at(0.0), at(x)], frozen).unwrap();
        let old = save(1.0, true);
        assert!(!save(1.1, true).differs_from(&old));
        assert!(save(2.0, true).differs_from(&old));
        assert!(save(1.0, false).differs_from(&old));
        let renamed = SavedLayout::capture(&nodes(&["a", "c"]), &[at(0.0), at(1.0)], true);
        assert!(renamed.unwrap().differs_from(&old));
    }

    #[test]
    fn new_nodes_go_beside_their_neighbours_and_apart_from_each_other() {
        // 0 and 1 are placed; 2 and 3 hang on 0; 4 hangs on 3; 5 has no link.
        let links = [vec![2, 3], vec![], vec![0], vec![0, 4], vec![3], vec![]];
        let mut placed = [true, true, false, false, false, false];
        let seed = Vec3::splat(900.0);
        let mut p = [at(10.0), at(20.0), seed, seed, seed, seed];
        place_beside_neighbours(&links, &mut placed, &mut p);
        assert_eq!((p[0], p[1], p[5]), (at(10.0), at(20.0), seed));
        assert_eq!(placed, [true, true, true, true, true, false]);
        for (new, beside) in [(2, 0), (3, 0), (4, 3)] {
            assert!((p[new].distance(p[beside]) - NEIGHBOUR_OFFSET).abs() < 1e-3);
        }
        assert!(p[2].distance(p[3]) > 1.0);
    }
}
