//! When this headset's head and hands are sent to the room, and which of them.
//!
//! The room frame is documented in `docs/XR-client.md` ("People in the same room"): metres,
//! Godot axes, the floor at y = 0. The scene hands [`PosePacer::next`] a pose on every physics
//! tick; the pacer passes on only what every presence server accepts:
//!
//! * at most one pose per [`MIN_INTERVAL_US`], so no more than 20 in any second, which is what
//!   Codescape relays;
//! * nothing outside the room, nothing that is not a number;
//! * nothing that has moved faster than [`MAX_SPEED_MPS`] since the last pose sent. A glide to a
//!   node or a cut in the dark is faster than a person, and the server puts a member out after ten
//!   such poses in a second. So the pacer is silent until the distance is one that could have been
//!   covered in the time since, and then sends where the person now is;
//! * no hand out of the head's reach. A hand that fails a check is left out, and the head is sent
//!   without it.
//!
//! The checks are the server's own (`visionclaw_xr_presence::validate`), with a margin.

use std::time::Instant;

use visionclaw_xr_presence::validate::DEFAULT_MAX_VELOCITY_MPS;
use visionclaw_xr_presence::{hand_reach, velocity_gate, world_bounds, Aabb, PoseFrame, Transform};

/// Least time between two poses.
pub const MIN_INTERVAL_US: u64 = 50_000;
/// Fastest movement sent: nine tenths of what the server allows.
pub const MAX_SPEED_MPS: f32 = DEFAULT_MAX_VELOCITY_MPS * 0.9;
/// Half the side of the room. The server's is 50 m.
pub const ROOM_HALF_EXTENT_M: f32 = 49.5;
/// Farthest a hand is sent from the head. The server allows 1.5 m unless told otherwise.
pub const HAND_REACH_M: f32 = 1.4;

/// Microseconds since the Unix epoch that never run backwards, as the server requires of poses:
/// the wall clock is read once and a monotonic one counts from there.
#[derive(Debug)]
pub struct PoseClock {
    epoch_us: u64,
    started: Instant,
}

impl PoseClock {
    /// A clock that starts from the wall clock's present time.
    pub fn new(wall_clock_us: u64) -> Self {
        Self {
            epoch_us: wall_clock_us,
            started: Instant::now(),
        }
    }

    /// The present time.
    pub fn now_us(&self) -> u64 {
        self.epoch_us + self.started.elapsed().as_micros() as u64
    }
}

/// Decides, tick by tick, what to send. See the module text.
#[derive(Debug, Default)]
pub struct PosePacer {
    last: Option<PoseFrame>,
}

impl PosePacer {
    /// Forget the last pose sent: a new session is not measured against the one before.
    pub fn reset(&mut self) {
        self.last = None;
    }

    /// The frame to send now, if there is one.
    pub fn next(
        &mut self,
        now_us: u64,
        head: Transform,
        left_hand: Option<Transform>,
        right_hand: Option<Transform>,
    ) -> Option<PoseFrame> {
        if let Some(last) = &self.last {
            if now_us < last.timestamp_us.saturating_add(MIN_INTERVAL_US) {
                return None;
            }
        }
        let head = in_room(head)?;
        if let Some(last) = &self.last {
            if !could_have_moved(&last.head, &head, last.timestamp_us, now_us) {
                return None;
            }
        }
        let hand = |hand: Option<Transform>, before: Option<Transform>| {
            let hand = in_room(hand?)?;
            hand_reach(&head, &hand, HAND_REACH_M).ok()?;
            match (before, &self.last) {
                (Some(before), Some(last))
                    if !could_have_moved(&before, &hand, last.timestamp_us, now_us) =>
                {
                    None
                }
                _ => Some(hand),
            }
        };
        let frame = PoseFrame {
            timestamp_us: now_us,
            head,
            left_hand: hand(left_hand, self.last.as_ref().and_then(|l| l.left_hand)),
            right_hand: hand(right_hand, self.last.as_ref().and_then(|l| l.right_hand)),
        };
        self.last = Some(frame.clone());
        Some(frame)
    }
}

/// `t` with a unit rotation, if it is a place in the room.
fn in_room(mut t: Transform) -> Option<Transform> {
    let length = t.quaternion_magnitude();
    if !length.is_finite() || length < 1e-3 {
        return None;
    }
    t.rotation = t.rotation.map(|c| c / length);
    if !t.position.iter().all(|c| c.is_finite()) {
        return None;
    }
    world_bounds(&t, &Aabb::symmetric(ROOM_HALF_EXTENT_M)).ok()?;
    Some(t)
}

fn could_have_moved(from: &Transform, to: &Transform, from_us: u64, to_us: u64) -> bool {
    let at = |timestamp_us, place: &Transform| PoseFrame {
        timestamp_us,
        head: *place,
        left_hand: None,
        right_hand: None,
    };
    velocity_gate(&at(from_us, from), &at(to_us, to), MAX_SPEED_MPS).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use visionclaw_xr_presence::monotonic_timestamp;

    /// One physics tick at 90 Hz.
    const TICK_US: u64 = 11_111;

    fn at(x: f32, y: f32, z: f32) -> Transform {
        Transform {
            position: [x, y, z],
            rotation: [0.0, 0.0, 0.0, 1.0],
        }
    }

    /// What the server's room actor asks of each frame, at its own limits.
    fn server_accepts(prev: Option<&PoseFrame>, next: &PoseFrame) {
        let bounds = Aabb::symmetric(50.0);
        for t in [
            Some(&next.head),
            next.left_hand.as_ref(),
            next.right_hand.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            world_bounds(t, &bounds).unwrap();
            hand_reach(&next.head, t, 1.5).unwrap();
        }
        if let Some(prev) = prev {
            monotonic_timestamp(prev.timestamp_us, next.timestamp_us).unwrap();
            velocity_gate(prev, next, DEFAULT_MAX_VELOCITY_MPS).unwrap();
        }
    }

    /// Run `seconds` of ticks with the head where `path` says, and return what was sent, having
    /// checked it against the server's rules.
    fn run(seconds: f32, path: impl Fn(f32) -> Transform) -> Vec<PoseFrame> {
        let mut pacer = PosePacer::default();
        let mut sent: Vec<PoseFrame> = Vec::new();
        for tick in 0..(seconds * 90.0) as u64 {
            let t = tick as f32 / 90.0;
            let head = path(t);
            let mut hand = head;
            hand.position[1] -= 0.4;
            if let Some(frame) = pacer.next(tick * TICK_US, head, Some(hand), None) {
                server_accepts(sent.last(), &frame);
                sent.push(frame);
            }
        }
        sent
    }

    #[test]
    fn the_rate_is_steady_and_never_above_twenty_in_a_second() {
        let sent = run(10.0, |t| at(t * 0.1, 1.6, 0.0));
        assert!((170..=200).contains(&sent.len()), "{} in 10 s", sent.len());
        for (i, first) in sent.iter().enumerate() {
            let within = sent[i..]
                .iter()
                .take_while(|f| f.timestamp_us < first.timestamp_us + 1_000_000)
                .count();
            assert!(within <= 20, "{within} in one second");
        }
    }

    /// The teleport to a node: any distance in half a second.
    #[test]
    fn a_glide_faster_than_a_person_is_not_sent_and_its_end_is() {
        for distance in [2.0_f32, 10.0, 40.0] {
            let sent = run(6.0, |t| {
                let a = ((t - 1.0) / 0.5).clamp(0.0, 1.0);
                at(distance * a * a * (3.0 - 2.0 * a), 1.6, 0.0)
            });
            let end = sent.last().unwrap();
            assert_eq!(end.head.position[0], distance);
            assert!(end.left_hand.is_some());
            let longest = sent
                .windows(2)
                .map(|w| w[1].timestamp_us - w[0].timestamp_us)
                .max()
                .unwrap();
            assert!(longest < 3_000_000, "{distance} m: silent for {longest} us");
        }
    }

    #[test]
    fn nothing_is_sent_from_outside_the_room_or_from_nowhere() {
        let mut pacer = PosePacer::default();
        for bad in [
            at(60.0, 1.6, 0.0),
            at(f32::NAN, 1.6, 0.0),
            Transform {
                position: [0.0; 3],
                rotation: [0.0; 4],
            },
        ] {
            assert_eq!(pacer.next(1_000_000, bad, None, None), None);
        }
        // None of them counts as the last pose.
        assert!(pacer
            .next(1_000_001, at(0.0, 1.6, 0.0), None, None)
            .is_some());
    }

    #[test]
    fn a_hand_that_would_be_refused_is_left_out_and_the_head_is_sent() {
        let mut pacer = PosePacer::default();
        let head = at(0.0, 1.6, 0.0);
        let near = at(0.3, 1.2, 0.0);
        let first = pacer
            .next(0, head, Some(near), Some(at(3.0, 1.6, 0.0)))
            .unwrap();
        assert!(first.left_hand.is_some());
        assert_eq!(first.right_hand, None, "out of reach");
        // 1.3 m in 50 ms is 26 m/s.
        let second = pacer
            .next(50_000, head, Some(at(-1.0, 1.2, 0.0)), None)
            .unwrap();
        assert_eq!(second.left_hand, None, "too fast");
        let third = pacer
            .next(100_000, head, Some(at(-1.0, 1.2, 0.0)), None)
            .unwrap();
        assert!(third.left_hand.is_some(), "there again");
    }

    #[test]
    fn a_rotation_that_has_drifted_is_made_whole() {
        let mut head = at(0.0, 1.6, 0.0);
        head.rotation = [0.0, 0.0, 0.0, 1.2];
        let frame = PosePacer::default().next(0, head, None, None).unwrap();
        server_accepts(None, &frame);
    }

    #[test]
    fn a_new_session_starts_afresh() {
        let mut pacer = PosePacer::default();
        assert!(pacer.next(0, at(0.0, 1.6, 0.0), None, None).is_some());
        assert_eq!(pacer.next(60_000, at(30.0, 1.6, 0.0), None, None), None);
        pacer.reset();
        assert!(pacer.next(60_000, at(30.0, 1.6, 0.0), None, None).is_some());
    }
}
