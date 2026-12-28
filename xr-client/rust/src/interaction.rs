//! Hand-tracking ray cast and pinch detection. Thresholds ported verbatim
//! from `client/src/immersive/hooks/useVRHandTracking.ts` so behaviour matches
//! the deprecated browser path until QE re-grounds them.

// gdext's #[godot_api] expands to closures returning its own CallError
// (176 bytes); that generated code is outside this crate's control.
#![allow(clippy::result_large_err)]

use tracing::trace;

#[cfg(not(test))]
use godot::prelude::*;

/// How far a ray reaches unless [`XrInteraction::set_max_distance`] says otherwise. The scene
/// does so in a room whose far corner lies further off (`room_size.gd` `ray_reach`).
pub const MAX_RAY_DISTANCE_M: f32 = 30.0;
// Acquisition radius around the ray line ≈ the node's rendered world radius, so a
// grab is a near-literal ray/sphere intersection rather than a fat-tube capture.
// Best-aligned candidate within this wins (see find_target).
pub const TARGET_RADIUS_M: f32 = 0.05;
/// Tangent of 1.5 degrees: far away a node is reached within this angle of the ray, where a
/// tube of the node's own size would ask for a steadier hand than people have.
pub const TARGET_CONE_TAN: f32 = 0.026_186;
pub const ACTIVATION_THRESHOLD: f32 = 0.7;
/// A press or pinch ends below this (graph_scene.gd `GRAB_RELEASE`), so a value
/// wavering around the activation threshold stays one press.
pub const RELEASE_THRESHOLD: f32 = 0.4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandSide {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandRay {
    pub origin: [f32; 3],
    pub direction: [f32; 3],
    pub pinch_strength: f32,
    pub is_tracking: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TargetCandidate {
    pub node_id: u32,
    pub position: [f32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RaycastHit {
    pub node_id: u32,
    pub distance: f32,
}

pub fn find_target(ray: &HandRay, candidates: &[TargetCandidate]) -> Option<RaycastHit> {
    find_target_with(ray, MAX_RAY_DISTANCE_M, candidates, |_| TARGET_RADIUS_M)
}

/// [`find_target`] with a reach (metres along the ray), and an acquisition radius (metres)
/// per candidate, by index.
pub fn find_target_with(
    ray: &HandRay,
    max_distance: f32,
    candidates: &[TargetCandidate],
    radius_of: impl Fn(usize) -> f32,
) -> Option<RaycastHit> {
    find_target_index(
        ray,
        max_distance,
        candidates.len(),
        |i| candidates[i].position,
        |i, _| radius_of(i),
    )
    .map(|(i, distance)| RaycastHit {
        node_id: candidates[i].node_id,
        distance,
    })
}

/// How far (metres) from the ray a node of acquisition radius `radius` is reached, `along`
/// metres away. The one rule for hovering, selecting, the node menu and grabbing, so that
/// the node shown under the ray is the one the press gets.
pub fn reach(radius: f32, along: f32) -> f32 {
    radius.max(along * TARGET_CONE_TAN)
}

/// Acquisition radius of candidate `i` when candidates come in runs (one per volume,
/// run `k` ending before `ends[k]`), each with its own radius.
pub fn run_radius(i: usize, ends: &[i32], radii: &[f32]) -> f32 {
    ends.iter()
        .position(|&e| (i as i64) < i64::from(e))
        .and_then(|k| radii.get(k).copied())
        .unwrap_or(TARGET_RADIUS_M)
}

/// The scan behind [`find_target`]: best-aligned candidate index and its distance.
/// Reads positions in place, because it runs every frame for each hovering hand.
fn find_target_index(
    ray: &HandRay,
    max_distance: f32,
    count: usize,
    position_of: impl Fn(usize) -> [f32; 3],
    reach_of: impl Fn(usize, f32) -> f32,
) -> Option<(usize, f32)> {
    if !ray.is_tracking {
        return None;
    }
    let dir = normalise(ray.direction);
    let mut best: Option<((usize, f32), f32)> = None;
    for i in 0..count {
        let p = position_of(i);
        let to = [
            p[0] - ray.origin[0],
            p[1] - ray.origin[1],
            p[2] - ray.origin[2],
        ];
        let along = dot(&to, &dir);
        if along <= 0.0 || along > max_distance {
            continue;
        }
        // Explicit rejection vector: sq_len(to) - along² cancels catastrophically
        // in f32 when |to| >> radius, misclassifying exact-boundary hits.
        let perp = [
            to[0] - along * dir[0],
            to[1] - along * dir[1],
            to[2] - along * dir[2],
        ];
        let perp_sq = sq_len(&perp);
        let r = reach_of(i, along);
        let r_sq = r * r;
        if perp_sq > r_sq {
            continue;
        }
        let candidate_hit = (i, along);
        // Select the node best aligned with the ray (smallest perpendicular
        // offset = what the user is actually pointing at), tie-breaking by the
        // nearer node. Nearest-along alone grabs a near-camera node inside the
        // acquisition tube and feels random.
        match best {
            None => best = Some((candidate_hit, perp_sq)),
            Some((prev_hit, prev_perp)) => {
                let better_aligned = perp_sq < prev_perp - 1e-6;
                let tied_but_nearer = (perp_sq - prev_perp).abs() <= 1e-6 && along < prev_hit.1;
                if better_aligned || tied_but_nearer {
                    best = Some((candidate_hit, perp_sq));
                }
            }
        }
    }
    trace!(?best, "find_target result");
    best.map(|(hit, _)| hit)
}

pub fn is_grab_active(ray: &HandRay) -> bool {
    ray.is_tracking && ray.pinch_strength >= ACTIVATION_THRESHOLD
}

fn dot(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sq_len(a: &[f32; 3]) -> f32 {
    dot(a, a)
}

fn normalise(v: [f32; 3]) -> [f32; 3] {
    let len = sq_len(&v).sqrt();
    if len < f32::EPSILON {
        return [0.0, 0.0, -1.0];
    }
    [v[0] / len, v[1] / len, v[2] / len]
}

#[cfg(not(test))]
#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct XrInteraction {
    base: Base<RefCounted>,
    /// Candidate index of the hit being signalled, -1 outside a signal.
    hit_index: i32,
    max_distance: f32,
}

#[cfg(not(test))]
#[godot_api]
impl XrInteraction {
    #[signal]
    fn node_targeted(node_id: u32, distance: f32);

    #[signal]
    fn node_grabbed(node_id: u32, position: Vector3);

    #[func]
    fn create() -> Gd<Self> {
        Gd::from_init_fn(|base| Self {
            base,
            hit_index: -1,
            max_distance: MAX_RAY_DISTANCE_M,
        })
    }

    /// How far (metres) both hands' rays reach nodes from now on.
    #[func]
    fn set_max_distance(&mut self, metres: f32) {
        if metres.is_finite() && metres > 0.0 {
            self.max_distance = metres;
        }
    }

    /// Index into the candidate arrays of the node being signalled, for use inside a
    /// `node_targeted` or `node_grabbed` handler; -1 at any other time. Ids are unique
    /// only within one connection, so an id alone does not say which run was hit.
    #[func]
    fn hit_index(&self) -> i32 {
        self.hit_index
    }

    /// Reports the node under the ray (`node_targeted`) and, at a grabbing pinch, the
    /// grab (`node_grabbed`). Candidates may come in runs, one per volume: run `k` ends
    /// before `run_ends[k]` and is caught within [`reach`] of `run_radii[k]`. With
    /// no runs every candidate uses [`TARGET_RADIUS_M`].
    #[allow(clippy::too_many_arguments)] // a flat signature is what GDScript can call
    #[func]
    fn evaluate_ray_sized(
        &mut self,
        origin: Vector3,
        direction: Vector3,
        pinch_strength: f32,
        candidate_ids: PackedInt32Array,
        candidate_positions: PackedVector3Array,
        run_ends: PackedInt32Array,
        run_radii: PackedFloat32Array,
    ) {
        let ray = HandRay {
            origin: [origin.x, origin.y, origin.z],
            direction: [direction.x, direction.y, direction.z],
            pinch_strength,
            is_tracking: true,
        };
        let ids = candidate_ids.as_slice();
        let positions = candidate_positions.as_slice();
        let hit = find_target_index(
            &ray,
            self.max_distance,
            ids.len().min(positions.len()),
            |i| [positions[i].x, positions[i].y, positions[i].z],
            |i, along| {
                let radius = run_radius(i, run_ends.as_slice(), run_radii.as_slice());
                reach(radius, along)
            },
        );
        let Some((i, distance)) = hit else {
            return;
        };
        let (node_id, position) = (ids[i] as u32, positions[i]);
        self.hit_index = i as i32;
        self.base_mut().emit_signal(
            "node_targeted",
            &[Variant::from(node_id), Variant::from(distance)],
        );
        if is_grab_active(&ray) {
            self.base_mut().emit_signal(
                "node_grabbed",
                &[Variant::from(node_id), Variant::from(position)],
            );
        }
        self.hit_index = -1;
    }

    /// Index of the candidate [`Self::evaluate_ray_sized`] would report, or -1. No signal.
    #[func]
    fn pick_sized(
        &self,
        origin: Vector3,
        direction: Vector3,
        candidate_positions: PackedVector3Array,
        run_ends: PackedInt32Array,
        run_radii: PackedFloat32Array,
    ) -> i32 {
        let ray = HandRay {
            origin: [origin.x, origin.y, origin.z],
            direction: [direction.x, direction.y, direction.z],
            pinch_strength: 0.0,
            is_tracking: true,
        };
        let positions = candidate_positions.as_slice();
        find_target_index(
            &ray,
            self.max_distance,
            positions.len(),
            |i| [positions[i].x, positions[i].y, positions[i].z],
            |i, along| {
                let radius = run_radius(i, run_ends.as_slice(), run_radii.as_slice());
                reach(radius, along)
            },
        )
        .map_or(-1, |(i, _)| i as i32)
    }

    /// [`Self::evaluate_ray_sized`] with one radius for every candidate.
    #[func]
    fn evaluate_ray(
        &mut self,
        origin: Vector3,
        direction: Vector3,
        pinch_strength: f32,
        candidate_ids: PackedInt32Array,
        candidate_positions: PackedVector3Array,
    ) {
        self.evaluate_ray_sized(
            origin,
            direction,
            pinch_strength,
            candidate_ids,
            candidate_positions,
            PackedInt32Array::new(),
            PackedFloat32Array::new(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ray_forward() -> HandRay {
        HandRay {
            origin: [0.0, 0.0, 0.0],
            direction: [0.0, 0.0, -1.0],
            pinch_strength: 0.0,
            is_tracking: true,
        }
    }

    #[test]
    fn finds_node_directly_in_front() {
        let candidates = vec![TargetCandidate {
            node_id: 1,
            position: [0.0, 0.0, -5.0],
        }];
        let hit = find_target(&ray_forward(), &candidates).unwrap();
        assert_eq!(hit.node_id, 1);
        assert!((hit.distance - 5.0).abs() < 1e-3);
    }

    #[test]
    fn ignores_node_behind_origin() {
        let candidates = vec![TargetCandidate {
            node_id: 1,
            position: [0.0, 0.0, 5.0],
        }];
        assert!(find_target(&ray_forward(), &candidates).is_none());
    }

    #[test]
    fn ignores_node_outside_max_distance() {
        let candidates = vec![TargetCandidate {
            node_id: 1,
            position: [0.0, 0.0, -(MAX_RAY_DISTANCE_M + 1.0)],
        }];
        assert!(find_target(&ray_forward(), &candidates).is_none());
    }

    #[test]
    fn a_larger_room_lets_the_ray_reach_further() {
        let at = |max: f32| {
            find_target_index(&ray_forward(), max, 1, |_| [0.0, 0.0, -60.0], |_, _| 0.05)
        };
        assert!(at(MAX_RAY_DISTANCE_M).is_none());
        assert_eq!(at(90.0), Some((0, 60.0)));
    }

    #[test]
    fn ignores_node_outside_radius() {
        let candidates = vec![TargetCandidate {
            node_id: 1,
            position: [TARGET_RADIUS_M + 0.5, 0.0, -5.0],
        }];
        assert!(find_target(&ray_forward(), &candidates).is_none());
    }

    #[test]
    fn picks_nearest_when_two_in_corridor() {
        let candidates = vec![
            TargetCandidate {
                node_id: 1,
                position: [0.0, 0.0, -10.0],
            },
            TargetCandidate {
                node_id: 2,
                position: [0.0, 0.0, -3.0],
            },
        ];
        let hit = find_target(&ray_forward(), &candidates).unwrap();
        assert_eq!(hit.node_id, 2);
    }

    #[test]
    fn untracked_hand_returns_none() {
        let mut ray = ray_forward();
        ray.is_tracking = false;
        let candidates = vec![TargetCandidate {
            node_id: 1,
            position: [0.0, 0.0, -5.0],
        }];
        assert!(find_target(&ray, &candidates).is_none());
    }

    #[test]
    fn pinch_below_threshold_not_grab() {
        let mut ray = ray_forward();
        ray.pinch_strength = ACTIVATION_THRESHOLD - 0.01;
        assert!(!is_grab_active(&ray));
    }

    #[test]
    fn pinch_at_threshold_is_grab() {
        let mut ray = ray_forward();
        ray.pinch_strength = ACTIVATION_THRESHOLD;
        assert!(is_grab_active(&ray));
    }

    #[test]
    fn radius_boundary_inclusive() {
        let candidates = vec![TargetCandidate {
            node_id: 1,
            position: [TARGET_RADIUS_M, 0.0, -5.0],
        }];
        let hit = find_target(&ray_forward(), &candidates);
        assert!(hit.is_some(), "node at exact target radius should hit");
    }

    #[test]
    fn zero_direction_ray_degenerates_safely() {
        // A ray with direction [0,0,0] normalises to [0,0,-1] per the
        // normalise() fallback. This should not panic.
        let ray = HandRay {
            origin: [0.0, 0.0, 0.0],
            direction: [0.0, 0.0, 0.0],
            pinch_strength: 0.0,
            is_tracking: true,
        };
        let candidates = vec![TargetCandidate {
            node_id: 1,
            position: [0.0, 0.0, -5.0],
        }];
        // The fallback direction is [0,0,-1], so a target at -5z should hit.
        let hit = find_target(&ray, &candidates);
        assert!(hit.is_some(), "zero direction should fallback to [0,0,-1]");
        assert_eq!(hit.unwrap().node_id, 1);
    }

    #[test]
    fn empty_candidates_returns_none() {
        assert!(find_target(&ray_forward(), &[]).is_none());
    }

    #[test]
    fn very_large_candidate_count() {
        // 1000 candidates along the ray, nearest should win.
        let candidates: Vec<TargetCandidate> = (1..=1000)
            .map(|i| TargetCandidate {
                node_id: i,
                position: [0.0, 0.0, -(i as f32 * 0.02 + 0.5)],
            })
            .collect();
        // Closest is node_id=1 at z = -0.52
        let hit = find_target(&ray_forward(), &candidates).unwrap();
        assert_eq!(hit.node_id, 1);
        assert!(hit.distance < 1.0);
    }

    #[test]
    fn diagonal_ray_finds_offset_target() {
        let inv_sqrt3 = 1.0_f32 / 3.0_f32.sqrt();
        let ray = HandRay {
            origin: [0.0, 0.0, 0.0],
            direction: [inv_sqrt3, inv_sqrt3, -inv_sqrt3],
            pinch_strength: 0.0,
            is_tracking: true,
        };
        // Place a candidate at (5, 5, -5). This point lies exactly on the ray
        // direction [1,1,-1]/sqrt(3). Distance from origin along the ray:
        // dot([5,5,-5], [1,1,-1]/sqrt(3)) = (5+5+5)/sqrt(3) = 15/sqrt(3).
        // Perpendicular distance should be ~0.
        let candidates = vec![TargetCandidate {
            node_id: 42,
            position: [5.0, 5.0, -5.0],
        }];
        let hit = find_target(&ray, &candidates);
        assert!(
            hit.is_some(),
            "diagonal ray should hit target along its direction"
        );
        assert_eq!(hit.unwrap().node_id, 42);
    }

    #[test]
    fn far_nodes_are_reached_by_angle_and_near_ones_by_size() {
        assert_eq!(reach(0.05, 1.0), 0.05);
        assert!((reach(0.05, 3.0) - 3.0 * 1.5_f32.to_radians().tan()).abs() < 1e-5);
        let at = |x: f32, z: f32| {
            let r = |_: usize, along: f32| reach(0.05, along);
            find_target_index(&ray_forward(), MAX_RAY_DISTANCE_M, 1, |_| [x, 0.0, -z], r).is_some()
        };
        assert!(at(0.07, 3.0));
        assert!(!at(0.085, 3.0));
        assert!(!at(0.07, 1.0));
    }

    #[test]
    fn each_run_is_caught_within_its_own_radius() {
        // Two volumes: large nodes (5 cm tube) then small ones (2 cm tube), both 3 cm off.
        let at = [[0.03, 0.0, -2.0], [0.03, 0.0, -1.0]];
        let pick = |radii: [f32; 2]| {
            find_target_index(
                &ray_forward(),
                MAX_RAY_DISTANCE_M,
                2,
                |i| at[i],
                |i, _| run_radius(i, &[1, 2], &radii),
            )
            .map(|(i, _)| i)
        };
        assert_eq!(
            pick([0.05, 0.02]),
            Some(0),
            "the small node is out of its tube"
        );
        assert_eq!(
            pick([0.05, 0.05]),
            Some(1),
            "equally aligned: the nearer one"
        );
        assert_eq!(pick([0.02, 0.02]), None);
        assert_eq!(
            run_radius(5, &[1, 2], &[0.1, 0.1]),
            TARGET_RADIUS_M,
            "past the runs"
        );
        assert_eq!(run_radius(0, &[], &[]), TARGET_RADIUS_M, "no runs");
    }
}
