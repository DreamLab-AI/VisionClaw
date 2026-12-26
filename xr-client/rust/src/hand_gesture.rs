//! Bare-hand gestures (ADR-2242): 26 joint positions a frame in, the state of a
//! controller out. `hand_input.gd` writes that state to a virtual `XRControllerTracker`,
//! so a hand goes through the same presses, picks and grabs as a controller and none of
//! that is repeated here.
//!
//! Everything above the `HandGestures` class is plain Rust in tracking space (metres, Y up,
//! floor at y = 0), driven in the tests by synthetic joints.
//!
//! | Hand | Reads as |
//! |---|---|
//! | thumb to index | trigger |
//! | fist | grip |
//! | thumb to middle finger, index apart | Menu button |
//! | index fingertip through a panel | trigger, aimed straight at the panel |
//! | open palm held to the face | brings the panel |
//!
//! One hold at a time: the first gesture to engage owns the hand until it ends, and the
//! others must be seen let go before they may begin.

// gdext's #[godot_api] expands to closures returning its own CallError
// (176 bytes); that generated code is outside this crate's control.
#![allow(clippy::result_large_err)]

#[cfg(not(test))]
use godot::prelude::*;

use crate::interaction::{ACTIVATION_THRESHOLD, RELEASE_THRESHOLD};

type V3 = nalgebra::Vector3<f32>;

/// Joints of `XR_EXT_hand_tracking`, in the order of Godot's `XRHandTracker.HandJoint`.
pub const JOINT_COUNT: usize = 26;
const PALM: usize = 0;
const WRIST: usize = 1;
const THUMB_TIP: usize = 5;
const INDEX_PROXIMAL: usize = 7;
const INDEX_TIP: usize = 10;
const MIDDLE_PROXIMAL: usize = 12;
const MIDDLE_TIP: usize = 15;
const RING_TIP: usize = 20;
const LITTLE_PROXIMAL: usize = 22;
const LITTLE_TIP: usize = 25;

/// A hand that vanishes keeps its last pose and hold this long, then lets go of everything.
pub const LOSS_GRACE_S: f32 = 0.15;
/// Faster than a person moves a hand: the tracker has jumped, so the frame is not believed.
pub const MAX_HAND_SPEED: f32 = 10.0;
/// Allowed on top of that for the time a hand was out of sight, so it may come back a
/// little way off and keep its hold.
const RETURN_SPEED: f32 = 3.0;
/// Hand speed is averaged over this long.
const SPEED_TAU_S: f32 = 0.1;
/// How long an open palm is held to the face before it brings the panel.
pub const PALM_HOLD_S: f32 = 0.6;
/// How long a middle-finger pinch must last to count as the Menu button.
pub const MENU_DEBOUNCE_S: f32 = 0.08;
/// How long controllers must have been gone before bare hands take over from them.
pub const HAND_TAKEOVER_S: f32 = 0.25;

/// Wrist to middle knuckle of the hand the distances below were chosen for.
const REFERENCE_HAND_M: f32 = 0.095;
/// Joint-centre distances at which a pinch reads 1 and 0. Pads touch at about 15 mm.
const PINCH_CLOSED_M: f32 = 0.015;
const PINCH_OPEN_M: f32 = 0.045;
/// Fingertip to palm centre at which a finger reads fully curled and straight.
const CURL_CLOSED_M: f32 = 0.045;
const CURL_OPEN_M: f32 = 0.085;
/// An index finger curled past this is part of a fist, not of a pinch or a poke.
const INDEX_FIST_CURL: f32 = 0.6;
/// Pinch strength is smoothed over this long, so one bad frame does not click.
const STRENGTH_TAU_S: f32 = 0.02;
/// Strength below this reads as no pull at all, so a relaxed hand hovers like a wand at rest.
const STRENGTH_DEADZONE: f32 = 0.15;

/// The palm faces the head within about 35 degrees, and stops doing so at 50.
const PALM_ON_COS: f32 = 0.82;
const PALM_OFF_COS: f32 = 0.64;
/// The summoning palm must be looked at (30 degrees) and nearly still.
const PALM_GAZE_COS: f32 = 0.866;
const PALM_MAX_SPEED: f32 = 0.3;

/// A palm lower than this under the eyes is resting: standing arms hang about 0.8 m down
/// and hands in a lap about 0.65 m, a hand held up to point under 0.5 m.
const RAISED_DROP_M: f32 = 0.55;

/// Touch: how near in front of a panel a fingertip takes over from the ray, how far it may
/// push through or draw back before the ray returns, and where a press begins and ends.
const TOUCH_ENTER_M: f32 = 0.10;
const TOUCH_LEAVE_M: f32 = 0.12;
const TOUCH_THROUGH_M: f32 = 0.10;
const TOUCH_PRESS_M: f32 = 0.006;
const TOUCH_RELEASE_M: f32 = 0.020;
/// The touching ray starts this far in front of the panel.
const TOUCH_RAY_M: f32 = 0.10;

/// Shoulder, from the head: below it and to the hand's side.
const SHOULDER_DOWN_M: f32 = 0.20;
const SHOULDER_SIDE_M: f32 = 0.17;
/// Share of the aim taken from the shoulder line; the rest is where the hand itself points.
const SHOULDER_SHARE: f32 = 0.65;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Head {
    pub position: V3,
    pub forward: V3,
}

/// A flat panel that can be touched. `half_x` and `half_y` run from its centre to its
/// right and top edges; the front is where `half_x × half_y` points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Surface {
    pub centre: V3,
    pub half_x: V3,
    pub half_y: V3,
}

/// One frame of a hand, as a controller would report it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandOut {
    pub active: bool,
    pub aim_origin: V3,
    pub aim_dir: V3,
    pub trigger: f32,
    pub grip: f32,
    pub menu: bool,
    /// The aim is a fingertip at a panel, not a ray from the hand.
    pub touching: bool,
    /// 0 to 1 while an open palm is held to the face.
    pub palm_charge: f32,
    /// True for the one frame on which that hold completes.
    pub summon: bool,
    /// The hand is held up, not resting low: only then may it move the user or call the
    /// menu and the panel. Pinch and fist work anywhere.
    pub raised: bool,
    /// The hand's place and pointing direction for others to see: the ray from the hand,
    /// also while a finger touches a panel and the aim jumps to just in front of it.
    pub hand_at: V3,
    pub hand_dir: V3,
}

impl HandOut {
    fn gone() -> Self {
        Self {
            active: false,
            aim_origin: V3::zeros(),
            aim_dir: -V3::z(),
            trigger: 0.0,
            grip: 0.0,
            menu: false,
            touching: false,
            palm_charge: 0.0,
            summon: false,
            raised: false,
            hand_at: V3::zeros(),
            hand_dir: -V3::z(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hold {
    None,
    Pinch,
    Fist,
    Menu,
}

/// Speed-adaptive low-pass (the one-euro filter, Casiez et al. 2012): steady when the hand
/// is still, no lag when it moves.
#[derive(Debug, Clone, Copy)]
struct Steady {
    value: Option<V3>,
    speed: f32,
    min_hz: f32,
    per_speed: f32,
}

impl Steady {
    fn new(min_hz: f32, per_speed: f32) -> Self {
        Self {
            value: None,
            speed: 0.0,
            min_hz,
            per_speed,
        }
    }

    fn step(&mut self, raw: V3, dt: f32, calm: f32) -> V3 {
        let Some(prev) = self.value else {
            self.value = Some(raw);
            self.speed = 0.0;
            return raw;
        };
        let blend = |hz: f32| 1.0 - (-std::f32::consts::TAU * hz * dt).exp();
        self.speed += ((raw - prev).norm() / dt - self.speed) * blend(1.0);
        let v = prev + (raw - prev) * blend((self.min_hz + self.per_speed * self.speed) * calm);
        self.value = Some(v);
        v
    }
}

/// How closed a gap is, 1 at `closed` and 0 at `open`, for a hand `scale` times the reference.
fn closeness(gap: f32, closed: f32, open: f32, scale: f32) -> f32 {
    ((open * scale - gap) / ((open - closed) * scale)).clamp(0.0, 1.0)
}

fn unit_or(v: V3, fallback: V3) -> V3 {
    v.try_normalize(1.0e-6).unwrap_or(fallback)
}

/// Curl of the most curled of the middle, ring and little fingers.
fn most_curled(curl: &impl Fn(usize) -> f32) -> f32 {
    [MIDDLE_TIP, RING_TIP, LITTLE_TIP]
        .into_iter()
        .map(curl)
        .fold(0.0, f32::max)
}

/// Where a fingertip is over a surface: (distance in front, normal, within its edges).
fn over(s: &Surface, tip: &V3) -> Option<(f32, V3, bool)> {
    let normal = s.half_x.cross(&s.half_y).try_normalize(1.0e-9)?;
    let to = tip - s.centre;
    let depth = to.dot(&normal);
    let inside = |half: &V3| to.dot(half).abs() <= half.norm_squared();
    Some((depth, normal, inside(&s.half_x) && inside(&s.half_y)))
}

/// One hand's gesture state.
#[derive(Debug, Clone)]
pub struct HandGesture {
    side: Side,
    hold: Hold,
    /// Each gesture may begin only after it has been seen let go.
    pinch_armed: bool,
    fist_armed: bool,
    menu_armed: bool,
    menu_t: f32,
    pinch: f32,
    middle: f32,
    fist: f32,
    touching: bool,
    touch_armed: bool,
    touch_down: bool,
    palm_facing: bool,
    palm_t: f32,
    palm_spent: bool,
    wrist: Option<V3>,
    speed: f32,
    lost_t: f32,
    last: HandOut,
    origin: Steady,
    dir: Steady,
}

impl HandGesture {
    pub fn new(side: Side) -> Self {
        Self {
            side,
            hold: Hold::None,
            pinch_armed: false,
            fist_armed: false,
            menu_armed: false,
            menu_t: 0.0,
            pinch: 1.0,
            middle: 1.0,
            fist: 1.0,
            touching: false,
            touch_armed: false,
            touch_down: false,
            palm_facing: false,
            palm_t: 0.0,
            palm_spent: false,
            wrist: None,
            speed: 0.0,
            lost_t: f32::INFINITY,
            last: HandOut::gone(),
            origin: Steady::new(2.0, 30.0),
            dir: Steady::new(1.0, 6.0),
        }
    }

    /// Drops every hold at once; the hand must be seen open before it does anything.
    pub fn reset(&mut self) {
        *self = Self::new(self.side);
    }

    /// One frame. `joints` is `None` when the hand is not tracked.
    pub fn step(
        &mut self,
        joints: Option<&[V3; JOINT_COUNT]>,
        head: Option<Head>,
        surfaces: &[Surface],
        dt: f32,
    ) -> HandOut {
        let dt = dt.clamp(1.0e-3, 0.1);
        // A head that is not a number would stay in the ray's filter for good.
        let head = head.filter(|h| {
            h.position
                .iter()
                .chain(h.forward.iter())
                .all(|c| c.is_finite())
        });
        let believed = joints.filter(|j| {
            j.iter().all(|p| p.iter().all(|c| c.is_finite()))
                && self.wrist.is_none_or(|w| {
                    (j[WRIST] - w).norm() <= MAX_HAND_SPEED * dt + RETURN_SPEED * self.lost_t
                })
        });
        let Some(j) = believed else {
            return self.lose(dt);
        };
        let moved = self.wrist.map_or(0.0, |w| (j[WRIST] - w).norm());
        self.speed += (moved / dt - self.speed) * (1.0 - (-dt / SPEED_TAU_S).exp());
        self.wrist = Some(j[WRIST]);
        self.lost_t = 0.0;
        self.last = self.read(j, head, surfaces, dt);
        self.last
    }

    fn lose(&mut self, dt: f32) -> HandOut {
        self.lost_t += dt;
        if self.lost_t > LOSS_GRACE_S {
            self.reset();
        }
        HandOut {
            summon: false,
            palm_charge: 0.0,
            ..self.last
        }
    }

    fn read(
        &mut self,
        j: &[V3; JOINT_COUNT],
        head: Option<Head>,
        surfaces: &[Surface],
        dt: f32,
    ) -> HandOut {
        let scale = ((j[MIDDLE_PROXIMAL] - j[WRIST]).norm() / REFERENCE_HAND_M).clamp(0.6, 1.4);
        let gap = |a: usize, b: usize| (j[a] - j[b]).norm();
        let curl = |tip: usize| closeness(gap(tip, PALM), CURL_CLOSED_M, CURL_OPEN_M, scale);
        let index_curl = curl(INDEX_TIP);
        let blend = 1.0 - (-dt / STRENGTH_TAU_S).exp();
        let ease = |value: &mut f32, target: f32| *value += (target - *value) * blend;
        let pinch_now = closeness(
            gap(THUMB_TIP, INDEX_TIP),
            PINCH_CLOSED_M,
            PINCH_OPEN_M,
            scale,
        );
        let middle_now = closeness(
            gap(THUMB_TIP, MIDDLE_TIP),
            PINCH_CLOSED_M,
            PINCH_OPEN_M,
            scale,
        );
        let fist_now = [INDEX_TIP, MIDDLE_TIP, RING_TIP, LITTLE_TIP]
            .into_iter()
            .map(curl)
            .fold(1.0, f32::min);
        ease(&mut self.pinch, pinch_now);
        ease(&mut self.middle, middle_now);
        ease(&mut self.fist, fist_now);

        // The palm: its normal comes from the knuckles, so no joint orientation is needed.
        let across = (j[INDEX_PROXIMAL] - j[WRIST]).cross(&(j[LITTLE_PROXIMAL] - j[WRIST]));
        let normal = unit_or(
            if self.side == Side::Right {
                across
            } else {
                -across
            },
            -V3::y(),
        );
        let facing = head.map_or(-1.0, |h| {
            normal.dot(&unit_or(h.position - j[PALM], V3::zeros()))
        });
        self.palm_facing = facing
            >= if self.palm_facing {
                PALM_OFF_COS
            } else {
                PALM_ON_COS
            };
        if self.palm_facing {
            // A palm to the face belongs to the headset's own menu (Meta VRC.Quest.Input.8):
            // no pinch or fist begins here, nor from one carried out of it.
            self.disarm();
        } else {
            self.palm_spent = false;
        }

        let raised = head.is_none_or(|h| j[PALM].y >= h.position.y - RAISED_DROP_M);

        self.touch(j, surfaces, index_curl);
        self.hold_step(index_curl, curl(MIDDLE_TIP), raised, dt);
        let summon = self.palm(j, head, index_curl.max(most_curled(&curl)), raised, dt);

        let (aim_origin, aim_dir) = self.aim(j, head, dt);
        let mut out = HandOut {
            active: true,
            aim_origin,
            aim_dir,
            trigger: 0.0,
            grip: 0.0,
            menu: self.hold == Hold::Menu,
            touching: self.touching,
            palm_charge: (self.palm_t / PALM_HOLD_S).min(1.0),
            summon,
            raised,
            hand_at: aim_origin,
            hand_dir: aim_dir,
        };
        if let Some((at, dir)) = self.touch_ray(j, surfaces) {
            out.aim_origin = at;
            out.aim_dir = dir;
            out.trigger = if self.touch_down { 1.0 } else { 0.0 };
            return out;
        }
        match self.hold {
            Hold::Pinch => out.trigger = 1.0,
            Hold::Fist => out.grip = 1.0,
            // Short of a press the pull is shown, but never enough to be one: the scene's own
            // thresholds then see exactly the presses decided here.
            Hold::None if self.pinch_armed && self.pinch >= STRENGTH_DEADZONE => {
                out.trigger = self.pinch.min(RELEASE_THRESHOLD - 0.01);
            }
            Hold::None | Hold::Menu => {}
        }
        out
    }

    fn disarm(&mut self) {
        self.pinch_armed = false;
        self.fist_armed = false;
        self.menu_armed = false;
    }

    fn hold_step(&mut self, index_curl: f32, middle_curl: f32, raised: bool, dt: f32) {
        let held = match self.hold {
            Hold::None => false,
            Hold::Pinch => self.pinch >= RELEASE_THRESHOLD,
            Hold::Fist => self.fist >= RELEASE_THRESHOLD,
            Hold::Menu => self.middle >= RELEASE_THRESHOLD,
        };
        if held {
            return;
        }
        if self.hold != Hold::None {
            self.hold = Hold::None;
            self.disarm();
        }
        if self.palm_facing || self.touching {
            self.disarm();
            self.menu_t = 0.0;
            return;
        }
        self.pinch_armed |= self.pinch < RELEASE_THRESHOLD;
        self.fist_armed |= self.fist < RELEASE_THRESHOLD;
        self.menu_armed |= self.middle < RELEASE_THRESHOLD;
        let menu_shape = self.menu_armed
            && raised
            && self.middle >= ACTIVATION_THRESHOLD
            && self.pinch < RELEASE_THRESHOLD
            && index_curl < INDEX_FIST_CURL
            // A thumb resting on a curled finger is how a hand points, not a pinch.
            && middle_curl < INDEX_FIST_CURL;
        self.menu_t = if menu_shape { self.menu_t + dt } else { 0.0 };
        if self.fist_armed && self.fist >= ACTIVATION_THRESHOLD {
            self.hold = Hold::Fist;
        } else if self.pinch_armed
            && self.pinch >= ACTIVATION_THRESHOLD
            && index_curl < INDEX_FIST_CURL
        {
            self.hold = Hold::Pinch;
        } else if self.menu_t >= MENU_DEBOUNCE_S {
            self.hold = Hold::Menu;
            self.menu_t = 0.0;
        }
    }

    /// Charges while an open, still, looked-at palm faces the head. True once per showing.
    fn palm(
        &mut self,
        j: &[V3; JOINT_COUNT],
        head: Option<Head>,
        most_curled: f32,
        raised: bool,
        dt: f32,
    ) -> bool {
        let looked_at = head.is_some_and(|h| {
            unit_or(j[PALM] - h.position, V3::zeros()).dot(&unit_or(h.forward, V3::zeros()))
                >= PALM_GAZE_COS
        });
        let showing = self.palm_facing
            && raised
            && !self.palm_spent
            && self.hold == Hold::None
            && looked_at
            && self.speed <= PALM_MAX_SPEED
            && most_curled < 0.4
            && self.pinch < RELEASE_THRESHOLD
            && self.middle < RELEASE_THRESHOLD;
        if !showing {
            self.palm_t = 0.0;
            return false;
        }
        self.palm_t += dt;
        if self.palm_t < PALM_HOLD_S {
            return false;
        }
        self.palm_t = 0.0;
        self.palm_spent = true;
        true
    }

    /// The nearest surface the index fingertip is at, with its depth and normal.
    fn nearest(&self, tip: &V3, surfaces: &[Surface]) -> Option<(f32, V3)> {
        let range = if self.touching {
            -TOUCH_THROUGH_M..=TOUCH_LEAVE_M
        } else {
            // Only from the front: a finger behind a panel has not come to press it.
            0.0..=TOUCH_ENTER_M
        };
        surfaces
            .iter()
            .filter_map(|s| over(s, tip))
            .filter(|(depth, _, inside)| *inside && range.contains(depth))
            .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
            .map(|(depth, normal, _)| (depth, normal))
    }

    fn touch(&mut self, j: &[V3; JOINT_COUNT], surfaces: &[Surface], index_curl: f32) {
        let at = if self.hold == Hold::None && !self.palm_facing && index_curl < INDEX_FIST_CURL {
            self.nearest(&j[INDEX_TIP], surfaces)
        } else {
            None
        };
        let Some((depth, _)) = at else {
            self.touching = false;
            self.touch_armed = false;
            self.touch_down = false;
            return;
        };
        self.touching = true;
        if depth >= TOUCH_RELEASE_M {
            self.touch_armed = true;
            self.touch_down = false;
        } else if self.touch_armed && depth <= TOUCH_PRESS_M {
            self.touch_armed = false;
            self.touch_down = true;
        }
    }

    fn touch_ray(&self, j: &[V3; JOINT_COUNT], surfaces: &[Surface]) -> Option<(V3, V3)> {
        if !self.touching {
            return None;
        }
        let tip = j[INDEX_TIP];
        let (depth, normal) = self.nearest(&tip, surfaces)?;
        Some((tip + normal * (TOUCH_RAY_M - depth), -normal))
    }

    /// The pointing ray: from the index knuckle, which a pinch hardly moves, along the line
    /// from the shoulder with a share of where the hand points.
    fn aim(&mut self, j: &[V3; JOINT_COUNT], head: Option<Head>, dt: f32) -> (V3, V3) {
        let hand_dir = unit_or(j[MIDDLE_PROXIMAL] - j[WRIST], -V3::z());
        let raw_dir = head.map_or(hand_dir, |h| {
            let ahead = unit_or(V3::new(h.forward.x, 0.0, h.forward.z), -V3::z());
            let right = ahead.cross(&V3::y());
            let side = if self.side == Side::Right { 1.0 } else { -1.0 };
            let shoulder =
                h.position - V3::y() * SHOULDER_DOWN_M + right * (SHOULDER_SIDE_M * side);
            let reach = unit_or(j[INDEX_PROXIMAL] - shoulder, hand_dir);
            unit_or(
                reach * SHOULDER_SHARE + hand_dir * (1.0 - SHOULDER_SHARE),
                hand_dir,
            )
        });
        // Closing the fingers jolts the hand, so the ray is held steadier while they close.
        let calm = if self.hold == Hold::None && self.pinch > 0.25 {
            0.35
        } else {
            1.0
        };
        let origin = self.origin.step(j[INDEX_PROXIMAL], dt, calm);
        let dir = unit_or(self.dir.step(raw_dir, dt, calm), raw_dir);
        (origin, dir)
    }
}

/// What drives a hand's controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Source {
    #[default]
    Controller,
    Hand,
}

/// Chooses between a controller and the bare hand. A held controller always wins, at once;
/// the hand takes over only when the controller has been gone for [`HAND_TAKEOVER_S`].
#[derive(Debug, Clone, Copy, Default)]
pub struct SourceSwitch {
    source: Source,
    controller_seen: bool,
    away_t: f32,
}

impl SourceSwitch {
    pub fn source(&self) -> Source {
        self.source
    }

    /// True on the frame the source changes. The caller reports nothing tracked on that
    /// frame, which ends every press and grab of the old source.
    pub fn step(&mut self, controller: bool, hand: bool, dt: f32) -> bool {
        if controller {
            self.controller_seen = true;
            self.away_t = 0.0;
        } else {
            self.away_t += dt;
        }
        let next = match self.source {
            Source::Hand if controller => Source::Controller,
            Source::Controller
                if hand
                    && !controller
                    && (!self.controller_seen || self.away_t >= HAND_TAKEOVER_S) =>
            {
                Source::Hand
            }
            same => same,
        };
        let changed = next != self.source;
        self.source = next;
        changed
    }
}

/// A pinch at nothing moves the user: at the floor it teleports, elsewhere a sideways pull
/// turns. The ray at the start of the pinch decides which.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Travel {
    #[default]
    Idle,
    Teleport {
        held: f32,
        to: Option<V3>,
    },
    Turn {
        from: V3,
    },
}

/// How long a pinch at the floor is held before it shows a target, so a stray one does nothing.
pub const TELEPORT_ARM_S: f32 = 0.25;
/// How far a teleport reaches until the scene says otherwise (`RoomSize.hop_reach`).
pub const TELEPORT_REACH_M: f32 = 6.0;
/// The least a ray falls, as part of its length, to mean the floor. A flatter one is no aim, however
/// near the floor is: a hand held low, say. Where a teleport goes further than
/// [`TELEPORT_REACH_M`] a ray may be as much flatter.
pub const LEAST_FALL: f32 = 0.05;
/// Hand travel for one turn, and the size of a turn.
pub const TURN_PULL_M: f32 = 0.12;
pub const TURN_DEG: f32 = 30.0;

/// Where a ray meets the floor (y = 0), if it does so within `reach` metres.
pub fn floor_point(origin: V3, dir: V3, reach: f32) -> Option<V3> {
    if dir.y > -LEAST_FALL * (TELEPORT_REACH_M / reach).min(1.0) || origin.y <= 0.0 {
        return None;
    }
    let at = origin - dir * (origin.y / dir.y);
    let flat = V3::new(at.x - origin.x, 0.0, at.z - origin.z).norm();
    (flat <= reach).then_some(V3::new(at.x, 0.0, at.z))
}

impl Travel {
    pub fn begin(origin: V3, dir: V3, reach: f32) -> Self {
        // A ray at the floor but out of reach still means the floor. In a large room one flatter
        // than that reaches it too.
        if dir.y <= -LEAST_FALL || floor_point(origin, dir, reach).is_some() {
            Travel::Teleport {
                held: 0.0,
                to: None,
            }
        } else {
            Travel::Turn { from: origin }
        }
    }

    /// One held frame. `right` is the head's right, level. Returns turns to make now
    /// (positive to the right). A teleport goes at most `reach` metres.
    pub fn hold(&mut self, origin: V3, dir: V3, right: V3, reach: f32, dt: f32) -> i32 {
        match self {
            Travel::Idle => 0,
            Travel::Teleport { held, to } => {
                *held += dt;
                *to = floor_point(origin, dir, reach).filter(|_| *held >= TELEPORT_ARM_S);
                0
            }
            Travel::Turn { from } => {
                let pulled = (origin - *from).dot(&right);
                if pulled.abs() < TURN_PULL_M {
                    return 0;
                }
                *from = origin;
                pulled.signum() as i32
            }
        }
    }

    pub fn target(&self) -> Option<V3> {
        match self {
            Travel::Teleport { to, .. } => *to,
            _ => None,
        }
    }

    /// Ends the pinch: where to go, if it was let go (`released`) with a target. A hand that
    /// vanished goes nowhere.
    pub fn end(&mut self, released: bool) -> Option<V3> {
        std::mem::take(self).target().filter(|_| released)
    }
}

/// Bones drawn for a hand, as joint pairs: four of the thumb, four of each finger, and the
/// three gaps between knuckles.
pub const BONES: [(usize, usize); 23] = [
    (1, 2),
    (2, 3),
    (3, 4),
    (4, 5),
    (1, 7),
    (7, 8),
    (8, 9),
    (9, 10),
    (1, 12),
    (12, 13),
    (13, 14),
    (14, 15),
    (1, 17),
    (17, 18),
    (18, 19),
    (19, 20),
    (1, 22),
    (22, 23),
    (23, 24),
    (24, 25),
    (7, 12),
    (12, 17),
    (17, 22),
];
const BONE_RADIUS_M: f32 = 0.008;

/// `MultiMesh` rows (12 floats, no colour) that lay a unit capsule (radius 1, from -1 to 1 on
/// Y) along each bone.
pub fn bone_rows(j: &[V3; JOINT_COUNT]) -> Vec<f32> {
    let mut rows = Vec::with_capacity(BONES.len() * 12);
    for (a, b) in BONES {
        let along = j[b] - j[a];
        let y = unit_or(along, V3::y());
        let x = unit_or(
            y.cross(&if y.x.abs() < 0.9 { V3::x() } else { V3::z() }),
            V3::x(),
        );
        let z = x.cross(&y);
        let (x, z) = (x * BONE_RADIUS_M, z * BONE_RADIUS_M);
        let y = y * (along.norm() * 0.5 + BONE_RADIUS_M);
        let mid = (j[a] + j[b]) * 0.5;
        for k in 0..3 {
            rows.extend([x[k], y[k], z[k], mid[k]]);
        }
    }
    rows
}

/// The scene's side of this module: both hands, their sources and their pinch travel.
#[cfg(not(test))]
#[derive(GodotClass)]
#[class(no_init, base = RefCounted)]
pub struct HandGestures {
    hands: [HandGesture; 2],
    switches: [SourceSwitch; 2],
    travel: [Travel; 2],
    travel_reach: f32,
    out: [HandOut; 2],
    rows: [PackedFloat32Array; 2],
}

#[cfg(not(test))]
fn from_godot(v: Vector3) -> V3 {
    V3::new(v.x, v.y, v.z)
}

#[cfg(not(test))]
fn to_godot(v: V3) -> Vector3 {
    Vector3::new(v.x, v.y, v.z)
}

/// A pose at `origin` with -Z along `dir`, kept upright.
#[cfg(not(test))]
fn upright(origin: V3, dir: V3) -> Transform3D {
    let dir = to_godot(dir);
    let up = if dir.y.abs() < 0.99 {
        Vector3::UP
    } else {
        Vector3::BACK
    };
    Transform3D::new(Basis::looking_at(dir, up, false), to_godot(origin))
}

/// Hand 0 is the left, 1 the right; any other index reads as the right.
#[cfg(not(test))]
fn slot(hand: i32) -> usize {
    usize::from(hand != 0)
}

#[cfg(not(test))]
#[godot_api]
impl HandGestures {
    #[func]
    fn create() -> Gd<Self> {
        Gd::from_object(Self {
            hands: [HandGesture::new(Side::Left), HandGesture::new(Side::Right)],
            switches: Default::default(),
            travel: Default::default(),
            travel_reach: TELEPORT_REACH_M,
            out: [HandOut::gone(); 2],
            rows: Default::default(),
        })
    }

    /// Chooses the hand's source; true on the frame it changes (see [`SourceSwitch::step`]).
    #[func]
    fn step_source(&mut self, hand: i32, controller: bool, hand_tracked: bool, dt: f32) -> bool {
        let h = slot(hand);
        let changed = self.switches[h].step(controller, hand_tracked, dt);
        if changed {
            self.hands[h].reset();
            self.out[h] = HandOut::gone();
        }
        changed
    }

    /// Drops the hand's holds and travel at once (the headset took the focus).
    #[func]
    fn release(&mut self, hand: i32) {
        let h = slot(hand);
        self.hands[h].reset();
        self.travel[h] = Travel::Idle;
        self.out[h] = HandOut::gone();
    }

    #[func]
    fn is_hand(&self, hand: i32) -> bool {
        self.switches[slot(hand)].source() == Source::Hand
    }

    /// One frame of a hand, all in tracking space. `joints` holds 26 positions, or none when
    /// the hand is not tracked. `surfaces` holds three vectors a panel: centre, half width,
    /// half height.
    #[func]
    fn step(
        &mut self,
        hand: i32,
        joints: PackedVector3Array,
        head: Transform3D,
        surfaces: PackedVector3Array,
        dt: f32,
    ) {
        let h = slot(hand);
        let mut at = [V3::zeros(); JOINT_COUNT];
        let tracked = joints.len() == JOINT_COUNT;
        if tracked {
            for (to, from) in at.iter_mut().zip(joints.as_slice()) {
                *to = from_godot(*from);
            }
            self.rows[h] = PackedFloat32Array::from(bone_rows(&at).as_slice());
        }
        let panels: Vec<Surface> = surfaces
            .as_slice()
            .chunks_exact(3)
            .map(|s| Surface {
                centre: from_godot(s[0]),
                half_x: from_godot(s[1]),
                half_y: from_godot(s[2]),
            })
            .collect();
        let head = Head {
            position: from_godot(head.origin),
            forward: from_godot(-head.basis.col_c()),
        };
        self.out[h] = self.hands[h].step(tracked.then_some(&at), Some(head), &panels, dt);
    }

    #[func]
    fn active(&self, hand: i32) -> bool {
        self.out[slot(hand)].active
    }

    /// The aim pose: -Z along the ray, kept upright.
    #[func]
    fn aim(&self, hand: i32) -> Transform3D {
        let out = &self.out[slot(hand)];
        upright(out.aim_origin, out.aim_dir)
    }

    /// The pose others are shown (see [`HandOut::hand_at`]).
    #[func]
    fn presence(&self, hand: i32) -> Transform3D {
        let out = &self.out[slot(hand)];
        upright(out.hand_at, out.hand_dir)
    }

    #[func]
    fn trigger(&self, hand: i32) -> f32 {
        self.out[slot(hand)].trigger
    }

    #[func]
    fn grip(&self, hand: i32) -> f32 {
        self.out[slot(hand)].grip
    }

    #[func]
    fn menu(&self, hand: i32) -> bool {
        self.out[slot(hand)].menu
    }

    #[func]
    fn touching(&self, hand: i32) -> bool {
        self.out[slot(hand)].touching
    }

    #[func]
    fn palm_charge(&self, hand: i32) -> f32 {
        self.out[slot(hand)].palm_charge
    }

    #[func]
    fn summon(&self, hand: i32) -> bool {
        self.out[slot(hand)].summon
    }

    /// Rows for a 23-instance `MultiMesh` drawing the hand (see [`bone_rows`]).
    #[func]
    fn bones(&self, hand: i32) -> PackedFloat32Array {
        self.rows[slot(hand)].clone()
    }

    #[func]
    fn travel_begin(&mut self, hand: i32) {
        let h = slot(hand);
        if !self.out[h].raised {
            return; // a resting hand moves nobody
        }
        self.travel[h] = Travel::begin(
            self.out[h].aim_origin,
            self.out[h].aim_dir,
            self.travel_reach,
        );
    }

    /// How far a teleport may go, in metres.
    #[func]
    fn set_travel_reach(&mut self, reach: f32) {
        self.travel_reach = reach;
    }

    #[func]
    fn travelling(&self, hand: i32) -> bool {
        self.travel[slot(hand)] != Travel::Idle
    }

    /// One held frame; `right` is the head's right in tracking space. Returns turns to make.
    #[func]
    fn travel_hold(&mut self, hand: i32, right: Vector3, dt: f32) -> i32 {
        let h = slot(hand);
        let (origin, dir) = (self.out[h].aim_origin, self.out[h].aim_dir);
        self.travel[h].hold(origin, dir, from_godot(right), self.travel_reach, dt)
    }

    /// The floor point the pinch would go to, or (NaN, NaN, NaN).
    #[func]
    fn travel_target(&self, hand: i32) -> Vector3 {
        self.travel[slot(hand)]
            .target()
            .map_or(Vector3::splat(f32::NAN), to_godot)
    }

    /// Ends the pinch and returns where to go, or (NaN, NaN, NaN).
    #[func]
    fn travel_end(&mut self, hand: i32, released: bool) -> Vector3 {
        self.travel[slot(hand)]
            .end(released)
            .map_or(Vector3::splat(f32::NAN), to_godot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nalgebra::Rotation3;

    const DT: f32 = 1.0 / 90.0;

    /// What the fingers do. Gaps are between joint centres, in metres.
    #[derive(Clone, Copy)]
    enum Shape {
        Open,
        Point,
        Pinch(f32),
        MiddlePinch(f32),
        Fist,
    }

    /// A right hand, palm down, fingers along -Z, wrist at the origin; the left is its mirror.
    fn hand(side: Side, shape: Shape, size: f32) -> [V3; JOINT_COUNT] {
        let v = V3::new;
        let mut j = [V3::zeros(); JOINT_COUNT];
        j[PALM] = v(0.0, -0.005, -0.05);
        let knuckle_x = [-0.025, 0.0, 0.02, 0.04];
        let first = [6, 11, 16, 21];
        for (f, x) in first.into_iter().zip(knuckle_x) {
            j[f] = v(x * 0.6, 0.0, -0.03);
            j[f + 1] = v(x, 0.0, -0.095);
        }
        let straight = |j: &mut [V3; JOINT_COUNT], f: usize, x: f32| {
            for (k, z) in [(2, -0.13), (3, -0.155), (4, -0.178)] {
                j[f + k] = v(x, 0.0, z);
            }
        };
        let curled = |j: &mut [V3; JOINT_COUNT], f: usize, x: f32| {
            j[f + 2] = v(x, -0.03, -0.115);
            j[f + 3] = v(x, -0.045, -0.09);
            j[f + 4] = v(x, -0.035, -0.065);
        };
        for (f, x) in first.into_iter().zip(knuckle_x) {
            straight(&mut j, f, x);
        }
        let mut thumb = v(-0.08, -0.01, -0.08);
        match shape {
            Shape::Open => {}
            Shape::Point => {
                for f in [1, 2, 3] {
                    curled(&mut j, first[f], knuckle_x[f]);
                }
            }
            Shape::Pinch(gap) => {
                j[INDEX_TIP] = v(-0.035, -0.035, -0.135);
                thumb = j[INDEX_TIP] + v(-gap, 0.0, 0.0);
            }
            Shape::MiddlePinch(gap) => {
                j[MIDDLE_TIP] = v(-0.01, -0.045, -0.13);
                thumb = j[MIDDLE_TIP] + v(0.0, -gap, 0.0);
            }
            Shape::Fist => {
                for (f, x) in first.into_iter().zip(knuckle_x) {
                    curled(&mut j, f, x);
                }
                thumb = v(-0.02, -0.06, -0.08);
            }
        }
        j[2] = v(-0.03, -0.005, -0.03);
        j[3] = j[2].lerp(&thumb, 0.4);
        j[4] = j[2].lerp(&thumb, 0.75);
        j[THUMB_TIP] = thumb;
        for p in &mut j {
            *p *= size;
            if side == Side::Left {
                p.x = -p.x;
            }
        }
        j
    }

    fn placed(mut j: [V3; JOINT_COUNT], turn: Rotation3<f32>, at: V3) -> [V3; JOINT_COUNT] {
        for p in &mut j {
            *p = turn * *p + at;
        }
        j
    }

    const HEAD: Head = Head {
        position: V3::new(0.0, 1.6, 0.0),
        forward: V3::new(0.0, 0.0, -1.0),
    };

    /// In front of the chest, pointing ahead.
    fn ahead(side: Side, shape: Shape) -> [V3; JOINT_COUNT] {
        let x = if side == Side::Right { 0.2 } else { -0.2 };
        placed(
            hand(side, shape, 1.0),
            Rotation3::identity(),
            V3::new(x, 1.3, -0.35),
        )
    }

    /// Raised in front of the face, fingers up, with the palm or the back of the hand to it.
    fn raised(side: Side, shape: Shape, palm_to_face: bool) -> [V3; JOINT_COUNT] {
        let up = Rotation3::from_axis_angle(&V3::x_axis(), std::f32::consts::FRAC_PI_2);
        let about = if palm_to_face {
            std::f32::consts::PI
        } else {
            0.0
        };
        let turn = Rotation3::from_axis_angle(&V3::y_axis(), about) * up;
        placed(hand(side, shape, 1.0), turn, V3::new(0.0, 1.5, -0.4))
    }

    fn palm_up(side: Side, shape: Shape) -> [V3; JOINT_COUNT] {
        raised(side, shape, true)
    }

    struct Rig {
        g: HandGesture,
        side: Side,
        surfaces: Vec<Surface>,
    }

    impl Rig {
        fn new(side: Side) -> Self {
            Self {
                g: HandGesture::new(side),
                side,
                surfaces: Vec::new(),
            }
        }

        fn feed(&mut self, joints: &[V3; JOINT_COUNT], frames: usize) -> HandOut {
            let mut out = HandOut::gone();
            for _ in 0..frames {
                out = self.g.step(Some(joints), Some(HEAD), &self.surfaces, DT);
            }
            out
        }

        fn shape(&mut self, shape: Shape, frames: usize) -> HandOut {
            let j = ahead(self.side, shape);
            self.feed(&j, frames)
        }

        fn lose(&mut self, seconds: f32) -> HandOut {
            let mut out = HandOut::gone();
            for _ in 0..(seconds / DT).ceil() as usize {
                out = self.g.step(None, Some(HEAD), &self.surfaces, DT);
            }
            out
        }
    }

    fn both(test: impl Fn(Side)) {
        test(Side::Left);
        test(Side::Right);
    }

    #[test]
    fn an_open_hand_points_and_pulls_nothing() {
        both(|side| {
            let out = Rig::new(side).shape(Shape::Open, 20);
            assert!(out.active);
            assert_eq!((out.trigger, out.grip, out.menu), (0.0, 0.0, false));
            assert!(out.aim_dir.z < -0.8, "it points ahead: {:?}", out.aim_dir);
        });
    }

    #[test]
    fn a_pinch_is_a_full_pull_and_opening_lets_go() {
        both(|side| {
            let mut r = Rig::new(side);
            r.shape(Shape::Open, 10);
            let out = r.shape(Shape::Pinch(0.012), 12);
            assert_eq!((out.trigger, out.grip), (1.0, 0.0));
            assert!(r.shape(Shape::Open, 12).trigger < RELEASE_THRESHOLD);
        });
    }

    #[test]
    fn a_hand_that_arrives_pinched_must_open_first() {
        let mut r = Rig::new(Side::Right);
        assert_eq!(r.shape(Shape::Pinch(0.012), 60).trigger, 0.0);
        r.shape(Shape::Open, 10);
        assert_eq!(r.shape(Shape::Pinch(0.012), 12).trigger, 1.0);
    }

    #[test]
    fn a_noisy_pinch_is_one_press() {
        // The gap wavers by 6 mm around the point where a pinch engages (24 mm).
        let mut r = Rig::new(Side::Right);
        r.shape(Shape::Open, 10);
        let (mut presses, mut down) = (0, false);
        let mut seed: u32 = 7;
        for i in 0..400 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (seed >> 16) as f32 / 65_535.0 * 0.012 - 0.006;
            let settle = 0.034 - 0.010 * (i as f32 / 40.0).min(1.0);
            let now = r.shape(Shape::Pinch(settle + noise), 1).trigger >= ACTIVATION_THRESHOLD;
            presses += usize::from(now && !down);
            down = now;
        }
        assert_eq!(presses, 1);
        assert!(down);
    }

    #[test]
    fn one_bad_frame_neither_presses_nor_lets_go() {
        let mut r = Rig::new(Side::Right);
        r.shape(Shape::Pinch(0.05), 10);
        assert!(r.shape(Shape::Pinch(0.015), 1).trigger < RELEASE_THRESHOLD);
        r.shape(Shape::Pinch(0.05), 10);
        r.shape(Shape::Pinch(0.012), 20);
        assert_eq!(r.shape(Shape::Pinch(0.05), 1).trigger, 1.0);
        assert_eq!(r.shape(Shape::Pinch(0.012), 5).trigger, 1.0);
    }

    #[test]
    fn a_half_closed_hand_shows_a_pull_that_no_threshold_takes_for_a_press() {
        let mut r = Rig::new(Side::Right);
        r.shape(Shape::Open, 10);
        let t = r.shape(Shape::Pinch(0.027), 20).trigger;
        assert!(t > 0.0 && t < RELEASE_THRESHOLD, "{t}");
    }

    #[test]
    fn small_and_large_hands_pinch_alike() {
        for size in [0.75, 1.0, 1.25] {
            let mut r = Rig::new(Side::Right);
            let at = V3::new(0.2, 1.3, -0.35);
            let sized = |shape| placed(hand(Side::Right, shape, size), Rotation3::identity(), at);
            r.feed(&sized(Shape::Open), 10);
            assert_eq!(
                r.feed(&sized(Shape::Pinch(0.015)), 15).trigger,
                1.0,
                "{size}"
            );
            assert!(r.feed(&sized(Shape::Pinch(0.045)), 15).trigger < RELEASE_THRESHOLD);
        }
    }

    #[test]
    fn a_fist_grips_and_never_pulls_the_trigger() {
        both(|side| {
            let mut r = Rig::new(side);
            r.shape(Shape::Open, 10);
            for _ in 0..30 {
                let out = r.shape(Shape::Fist, 1);
                assert!(out.trigger < RELEASE_THRESHOLD);
                assert!(!out.menu);
            }
            assert_eq!(r.shape(Shape::Fist, 1).grip, 1.0);
            // Out of the fist through a pinch: the pinch must be seen open before it counts.
            let out = r.shape(Shape::Pinch(0.012), 30);
            assert_eq!((out.trigger, out.grip), (0.0, 0.0));
            assert_eq!(r.shape(Shape::Open, 12).grip, 0.0);
        });
    }

    #[test]
    fn a_pinch_that_closes_into_a_fist_stays_a_pinch() {
        let mut r = Rig::new(Side::Right);
        r.shape(Shape::Open, 10);
        r.shape(Shape::Pinch(0.012), 12);
        let mut j = ahead(Side::Right, Shape::Fist);
        j[THUMB_TIP] = j[INDEX_TIP];
        let out = r.feed(&j, 30);
        assert_eq!((out.trigger, out.grip), (1.0, 0.0));
    }

    #[test]
    fn a_middle_finger_pinch_is_the_menu_button_and_an_index_pinch_is_not() {
        both(|side| {
            let mut r = Rig::new(side);
            r.shape(Shape::Open, 10);
            assert!(!r.shape(Shape::Pinch(0.012), 30).menu);
            r.shape(Shape::Open, 12);
            let out = r.shape(Shape::MiddlePinch(0.012), 30);
            assert!(out.menu);
            assert!(out.trigger < RELEASE_THRESHOLD);
            assert!(!r.shape(Shape::Open, 12).menu);
        });
    }

    #[test]
    fn a_brush_of_the_middle_finger_opens_nothing() {
        let mut r = Rig::new(Side::Right);
        r.shape(Shape::Open, 10);
        for _ in 0..5 {
            assert!(!r.shape(Shape::MiddlePinch(0.012), 4).menu);
            assert!(!r.shape(Shape::Open, 12).menu);
        }
    }

    #[test]
    fn a_short_dropout_keeps_the_hold_and_a_long_one_lets_go_for_good() {
        both(|side| {
            let mut r = Rig::new(side);
            r.shape(Shape::Open, 10);
            r.shape(Shape::Pinch(0.012), 12);
            let out = r.lose(0.1);
            assert_eq!((out.active, out.trigger), (true, 1.0), "within the grace");
            assert_eq!(r.shape(Shape::Pinch(0.012), 3).trigger, 1.0);
            let out = r.lose(LOSS_GRACE_S + 0.05);
            assert_eq!((out.active, out.trigger, out.grip), (false, 0.0, 0.0));
            // Back in sight still pinching: not a new press until it opens.
            let out = r.shape(Shape::Pinch(0.012), 30);
            assert_eq!((out.active, out.trigger), (true, 0.0));
            r.shape(Shape::Open, 12);
            assert_eq!(r.shape(Shape::Pinch(0.012), 12).trigger, 1.0);
        });
    }

    #[test]
    fn a_fist_that_vanishes_lets_go_too() {
        let mut r = Rig::new(Side::Left);
        r.shape(Shape::Open, 10);
        assert_eq!(r.shape(Shape::Fist, 20).grip, 1.0);
        assert_eq!(r.lose(0.3).grip, 0.0);
        assert_eq!(r.shape(Shape::Fist, 20).grip, 0.0);
    }

    #[test]
    fn a_hand_that_jumps_across_the_room_does_not_carry_its_hold() {
        let mut r = Rig::new(Side::Right);
        r.shape(Shape::Open, 10);
        let held = r.shape(Shape::Pinch(0.012), 12);
        assert_eq!(held.trigger, 1.0);
        let far = placed(
            hand(Side::Right, Shape::Pinch(0.012), 1.0),
            Rotation3::identity(),
            V3::new(-1.5, 1.0, 1.0),
        );
        let out = r.feed(&far, 1);
        assert_eq!(out.aim_origin, held.aim_origin, "the jump is not followed");
        assert_eq!(r.feed(&far, 40).trigger, 0.0);
    }

    #[test]
    fn joints_that_are_not_numbers_are_a_lost_hand() {
        let mut r = Rig::new(Side::Right);
        r.shape(Shape::Open, 10);
        r.shape(Shape::Pinch(0.012), 12);
        let mut bad = ahead(Side::Right, Shape::Pinch(0.012));
        bad[INDEX_TIP].x = f32::NAN;
        let out = r.feed(&bad, 1);
        assert!(out.aim_origin.iter().all(|c| c.is_finite()));
        assert!(!r.feed(&bad, 30).active);
    }

    #[test]
    fn a_palm_held_to_the_face_summons_once_a_showing() {
        both(|side| {
            let mut r = Rig::new(side);
            let palm = palm_up(side, Shape::Open);
            let mut fired = 0;
            for _ in 0..200 {
                fired += usize::from(r.feed(&palm, 1).summon);
            }
            assert_eq!(fired, 1);
            r.shape(Shape::Open, 60);
            assert!((0..80).any(|_| r.feed(&palm, 1).summon), "shown again");
        });
    }

    #[test]
    fn a_glimpse_of_the_palm_or_the_back_of_the_hand_summons_nothing() {
        both(|side| {
            let mut r = Rig::new(side);
            let palm = palm_up(side, Shape::Open);
            assert!(!(0..40).any(|_| r.feed(&palm, 1).summon));
            r.shape(Shape::Open, 60);
            let back = raised(side, Shape::Open, false);
            assert!(!(0..200).any(|_| r.feed(&back, 1).summon));
        });
    }

    #[test]
    fn a_pinch_with_the_palm_to_the_face_is_left_to_the_headset() {
        both(|side| {
            let mut r = Rig::new(side);
            r.feed(&palm_up(side, Shape::Open), 10);
            for shape in [Shape::Pinch(0.012), Shape::MiddlePinch(0.012), Shape::Fist] {
                let out = r.feed(&palm_up(side, shape), 60);
                assert_eq!((out.trigger, out.grip, out.menu), (0.0, 0.0, false));
                assert!(!out.summon);
            }
            // Turning the hand over while still pinching does not press either.
            r.feed(&palm_up(side, Shape::Pinch(0.012)), 10);
            r.lose(0.3);
            assert_eq!(r.shape(Shape::Pinch(0.012), 30).trigger, 0.0);
        });
    }

    /// A panel facing the user, 0.5 m in front of the head.
    fn panel() -> Surface {
        Surface {
            centre: V3::new(0.2, 1.3, -0.6),
            half_x: V3::new(0.4, 0.0, 0.0),
            half_y: V3::new(0.0, 0.25, 0.0),
        }
    }

    /// A pointing hand whose index fingertip is `depth` in front of that panel.
    fn finger(side: Side, shape: Shape, depth: f32) -> [V3; JOINT_COUNT] {
        let j = hand(side, shape, 1.0);
        let at = V3::new(0.25, 1.35, -0.6 + depth) - j[INDEX_TIP];
        placed(j, Rotation3::identity(), at)
    }

    #[test]
    fn a_fingertip_through_the_panel_is_one_press_straight_at_it() {
        both(|side| {
            let mut r = Rig::new(side);
            r.surfaces = vec![panel()];
            assert!(!r.feed(&finger(side, Shape::Point, 0.2), 10).touching);
            let out = r.feed(&finger(side, Shape::Point, 0.05), 10);
            assert_eq!((out.touching, out.trigger), (true, 0.0));
            assert!((out.aim_dir - -V3::z()).norm() < 1.0e-4);
            assert!((out.aim_origin - V3::new(0.25, 1.35, -0.5)).norm() < 1.0e-4);
            // In, wavering at the surface, and out again.
            let (mut presses, mut down) = (0, false);
            for depth in [0.02, 0.005, 0.012, 0.004, -0.02, -0.03, 0.01, 0.0, 0.03] {
                let now = r.feed(&finger(side, Shape::Point, depth), 1).trigger > 0.5;
                presses += usize::from(now && !down);
                down = now;
            }
            assert_eq!((presses, down), (1, false));
            assert_eq!(r.feed(&finger(side, Shape::Point, 0.0), 1).trigger, 1.0);
        });
    }

    #[test]
    fn a_finger_from_behind_or_beside_the_panel_presses_nothing() {
        let mut r = Rig::new(Side::Right);
        r.surfaces = vec![panel()];
        for depth in [-0.09, -0.05, -0.01] {
            let out = r.feed(&finger(Side::Right, Shape::Point, depth), 10);
            assert_eq!((out.touching, out.trigger), (false, 0.0));
        }
        let mut r = Rig::new(Side::Right);
        r.surfaces = vec![Surface {
            centre: V3::new(1.2, 1.3, -0.6),
            ..panel()
        }];
        r.feed(&finger(Side::Right, Shape::Point, 0.05), 10);
        assert_eq!(
            r.feed(&finger(Side::Right, Shape::Point, 0.0), 10).trigger,
            0.0
        );
    }

    #[test]
    fn a_hand_holding_something_does_not_press_the_panel_it_passes() {
        let mut r = Rig::new(Side::Right);
        r.surfaces = vec![panel()];
        r.feed(&finger(Side::Right, Shape::Open, 0.2), 10);
        r.feed(&finger(Side::Right, Shape::Pinch(0.012), 0.2), 12);
        let out = r.feed(&finger(Side::Right, Shape::Pinch(0.012), 0.0), 20);
        assert_eq!(
            (out.touching, out.trigger),
            (false, 1.0),
            "still the same pinch"
        );
    }

    #[test]
    fn a_vanished_fingertip_lets_the_button_go() {
        let mut r = Rig::new(Side::Right);
        r.surfaces = vec![panel()];
        r.feed(&finger(Side::Right, Shape::Point, 0.05), 10);
        assert_eq!(
            r.feed(&finger(Side::Right, Shape::Point, 0.0), 2).trigger,
            1.0
        );
        assert_eq!(r.lose(0.3).trigger, 0.0);
        assert_eq!(
            r.feed(&finger(Side::Right, Shape::Point, 0.0), 10).trigger,
            0.0
        );
    }

    #[test]
    fn a_pinch_does_not_throw_the_ray() {
        both(|side| {
            let mut r = Rig::new(side);
            let before = r.shape(Shape::Open, 60).aim_dir;
            let after = r.shape(Shape::Pinch(0.012), 20).aim_dir;
            assert!(before.angle(&after).to_degrees() < 0.5);
        });
    }

    #[test]
    fn the_ray_is_steady_under_noise_and_follows_a_real_move() {
        let mut r = Rig::new(Side::Right);
        let still = r.shape(Shape::Open, 60);
        let mut seed: u32 = 3;
        let mut worst: f32 = 0.0;
        for _ in 0..200 {
            let mut j = ahead(Side::Right, Shape::Open);
            for p in &mut j {
                for c in p.iter_mut() {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    *c += (seed >> 16) as f32 / 65_535.0 * 0.002 - 0.001;
                }
            }
            worst = worst.max(still.aim_dir.angle(&r.feed(&j, 1).aim_dir));
        }
        assert!(worst.to_degrees() < 0.5, "{}", worst.to_degrees());
        let moved = V3::new(0.45, 1.3, -0.35);
        let to = placed(
            hand(Side::Right, Shape::Open, 1.0),
            Rotation3::identity(),
            moved,
        );
        for i in 1..=10 {
            let at = V3::new(0.2 + 0.025 * i as f32, 1.3, -0.35);
            r.feed(
                &placed(
                    hand(Side::Right, Shape::Open, 1.0),
                    Rotation3::identity(),
                    at,
                ),
                1,
            );
        }
        let out = r.feed(&to, 9);
        assert!((out.aim_origin - to[INDEX_PROXIMAL]).norm() < 0.02);
    }

    #[test]
    fn a_held_controller_wins_and_hands_wait_for_it_to_go() {
        let mut s = SourceSwitch::default();
        assert!(!s.step(true, true, DT));
        assert_eq!(
            s.source(),
            Source::Controller,
            "joints inferred from a held controller"
        );
        let mut waited = 0.0;
        while !s.step(false, true, DT) {
            waited += DT;
            assert!(waited < 1.0);
        }
        assert!(waited >= HAND_TAKEOVER_S - 2.0 * DT);
        assert_eq!(s.source(), Source::Hand);
        assert!(!s.step(false, false, DT), "a lost hand is still the source");
        assert!(
            s.step(true, true, DT),
            "a picked-up controller takes over at once"
        );
        assert_eq!(s.source(), Source::Controller);
        // A controller that only blinks keeps the hand out.
        for _ in 0..50 {
            assert!(!s.step(false, true, 0.1) && !s.step(true, true, DT));
        }
    }

    #[test]
    fn with_no_controller_ever_seen_hands_begin_at_once() {
        assert!(SourceSwitch::default().step(false, true, DT));
    }

    #[test]
    fn a_pinch_at_the_floor_teleports_on_release_and_not_on_loss() {
        let (from, down) = (V3::new(0.0, 1.2, 0.0), V3::new(0.0, -1.0, -2.0).normalize());
        let mut t = Travel::begin(from, down, TELEPORT_REACH_M);
        t.hold(from, down, V3::x(), TELEPORT_REACH_M, 0.1);
        assert_eq!(t.target(), None, "a quick pinch goes nowhere");
        t.hold(from, down, V3::x(), TELEPORT_REACH_M, 0.2);
        let to = t.target().expect("armed");
        assert!((to - V3::new(0.0, 0.0, -2.4)).norm() < 1.0e-4);
        assert_eq!(t.end(false), None);
        assert_eq!(t, Travel::Idle);
        let mut t = Travel::begin(from, down, TELEPORT_REACH_M);
        t.hold(from, down, V3::x(), TELEPORT_REACH_M, 0.3);
        assert_eq!(t.end(true), Some(to));
        // Raised off the floor, the target goes away and so does the jump.
        let mut t = Travel::begin(from, down, TELEPORT_REACH_M);
        t.hold(from, down, V3::x(), TELEPORT_REACH_M, 0.3);
        t.hold(from, -V3::z(), V3::x(), TELEPORT_REACH_M, 0.1);
        assert_eq!(t.end(true), None);
    }

    #[test]
    fn the_floor_is_found_only_within_reach() {
        let from = V3::new(0.0, 1.2, 0.0);
        assert_eq!(floor_point(from, -V3::z(), 6.0), None);
        assert_eq!(
            floor_point(from, V3::new(0.0, -0.1, -1.0).normalize(), 6.0),
            None
        );
        assert!(
            floor_point(from, V3::new(0.0, -0.1, -1.0).normalize(), 60.0).is_some(),
            "12 m off, in a large room"
        );
        assert_eq!(floor_point(V3::new(0.0, -0.2, 0.0), -V3::y(), 6.0), None);
    }

    #[test]
    fn in_a_large_room_a_flat_ray_goes_to_its_far_side_and_a_level_one_still_turns() {
        let from = V3::new(0.0, 1.2, 0.0);
        let at = |metres: f32| V3::new(0.0, -1.2, -metres).normalize();
        for (reach, metres, goes) in [(60.0, 59.0, true), (60.0, 61.0, false), (6.0, 59.0, false)] {
            let mut t = Travel::begin(from, at(metres), reach);
            assert_eq!(t != (Travel::Turn { from }), goes, "{metres} m of {reach}");
            t.hold(from, at(metres), V3::x(), reach, 0.3);
            assert_eq!(t.target().is_some(), goes);
            if let Some(to) = t.target() {
                assert_eq!(to.y, 0.0, "the floor's height");
                assert!((to.z + metres).abs() < 0.01);
            }
        }
        let low = V3::new(0.0, 0.1, 0.0);
        let flat = V3::new(0.0, -0.035, -1.0).normalize();
        assert_eq!(
            floor_point(low, flat, TELEPORT_REACH_M),
            None,
            "3 m off, but no aim"
        );
        assert_eq!(
            floor_point(low, V3::new(0.0, -0.004, -1.0).normalize(), 60.0),
            None
        );
        for level in [-V3::z(), V3::new(0.0, 0.02, -1.0).normalize()] {
            assert_eq!(Travel::begin(from, level, 60.0), Travel::Turn { from });
        }
    }

    #[test]
    fn a_pinch_pulled_sideways_turns_a_step_at_a_time() {
        let mut t = Travel::begin(V3::zeros(), -V3::z(), TELEPORT_REACH_M);
        let mut steps = Vec::new();
        for x in [0.05, 0.11, 0.13, 0.2, 0.26, 0.2, 0.13] {
            steps.push(t.hold(
                V3::new(x, 0.3, 0.0),
                -V3::z(),
                V3::x(),
                TELEPORT_REACH_M,
                DT,
            ));
        }
        assert_eq!(steps, [0, 0, 1, 0, 1, 0, -1]);
        assert_eq!(t.end(true), None);
    }

    /// Thumb tip laid on the curled middle finger, index out: how many people point.
    #[test]
    fn a_pointing_hand_with_its_thumb_on_a_curled_finger_is_not_the_menu_button() {
        both(|side| {
            let mut r = Rig::new(side);
            r.shape(Shape::Open, 10);
            let mut j = ahead(side, Shape::Point);
            j[THUMB_TIP] = j[MIDDLE_TIP];
            for _ in 0..90 {
                assert!(!r.feed(&j, 1).menu);
            }
        });
    }

    #[test]
    fn a_finger_just_off_the_edge_of_a_panel_does_not_press() {
        let mut r = Rig::new(Side::Right);
        r.surfaces = vec![panel()];
        // The fingertip is at x = 0.25; the panel's right edge is 5 mm short of it.
        r.surfaces[0].centre.x = 0.25 - 0.005 - 0.4;
        r.feed(&finger(Side::Right, Shape::Point, 0.05), 10);
        let out = r.feed(&finger(Side::Right, Shape::Point, 0.0), 10);
        assert_eq!((out.touching, out.trigger), (false, 0.0));
    }

    #[test]
    fn a_head_that_is_not_a_number_does_not_spoil_the_ray_for_good() {
        let mut r = Rig::new(Side::Right);
        r.shape(Shape::Open, 10);
        let lost = Head {
            position: V3::repeat(f32::NAN),
            forward: V3::repeat(f32::NAN),
        };
        let j = ahead(Side::Right, Shape::Open);
        let out = r.g.step(Some(&j), Some(lost), &[], DT);
        assert!(out.aim_dir.iter().all(|c| c.is_finite()));
        let out = r.feed(&j, 10);
        assert!(
            out.aim_dir.iter().all(|c| c.is_finite()),
            "{:?}",
            out.aim_dir
        );
    }

    /// The same shape, resting in the lap: 65 cm under the eyes.
    fn lap(mut j: [V3; JOINT_COUNT]) -> [V3; JOINT_COUNT] {
        let drop = V3::new(0.0, j[PALM].y - (HEAD.position.y - 0.65), 0.0);
        for p in &mut j {
            *p -= drop;
        }
        j
    }

    #[test]
    fn a_palm_resting_in_the_lap_summons_nothing_even_when_looked_at() {
        both(|side| {
            let mut r = Rig::new(side);
            let palm = lap(palm_up(side, Shape::Open));
            // Turned flat, palm to the head, and looked straight at.
            let to_head = unit_or(HEAD.position - palm[PALM], V3::y());
            let was = V3::new(0.0, 0.0, 1.0);
            let tip = Rotation3::rotation_between(&was, &to_head).unwrap();
            let at = palm[PALM];
            let j = palm.map(|p| tip * (p - at) + at);
            let head = Head {
                position: HEAD.position,
                forward: unit_or(at - HEAD.position, -V3::z()),
            };
            assert!(!(0..200).any(|_| r.g.step(Some(&j), Some(head), &[], DT).summon));
        });
    }

    #[test]
    fn a_hand_at_rest_is_not_raised_and_cannot_open_the_menu() {
        both(|side| {
            let mut r = Rig::new(side);
            assert!(r.shape(Shape::Open, 10).raised);
            assert!(!r.feed(&lap(ahead(side, Shape::Open)), 30).raised);
            let out = r.feed(&lap(ahead(side, Shape::MiddlePinch(0.012))), 60);
            assert!(!out.menu);
        });
    }

    /// A touching finger aims from in front of the panel; the hand itself has not moved there.
    #[test]
    fn a_touching_finger_does_not_move_where_the_hand_is() {
        let mut r = Rig::new(Side::Right);
        r.surfaces = vec![panel()];
        let j = finger(Side::Right, Shape::Point, 0.0);
        r.feed(&finger(Side::Right, Shape::Point, 0.05), 20);
        let out = r.feed(&j, 40);
        assert!(out.touching);
        assert!((out.hand_at - j[INDEX_PROXIMAL]).norm() < 0.005);
    }

    #[test]
    fn a_large_hand_pinches_across_a_wider_gap() {
        let mut r = Rig::new(Side::Right);
        let at = V3::new(0.2, 1.3, -0.35);
        let sized = |shape| placed(hand(Side::Right, shape, 1.35), Rotation3::identity(), at);
        r.feed(&sized(Shape::Open), 10);
        // 30 mm between the joints: a press for this hand, half a pull for the model one.
        assert_eq!(r.feed(&sized(Shape::Pinch(0.030 / 1.35)), 15).trigger, 1.0);
    }

    /// Palm turned `degrees` away from the line to the head.
    fn tilted(side: Side, shape: Shape, degrees: f32) -> [V3; JOINT_COUNT] {
        let at = V3::new(0.0, 1.45, -0.4);
        let to_head = unit_or(HEAD.position - at, V3::y());
        let axis = nalgebra::Unit::new_normalize(to_head.cross(&V3::x()));
        let normal = Rotation3::from_axis_angle(&axis, degrees.to_radians()) * to_head;
        let turn = Rotation3::rotation_between(&-V3::y(), &normal).unwrap();
        let j = hand(side, shape, 1.0);
        placed(j, turn, at - turn * j[PALM])
    }

    #[test]
    fn a_palm_that_was_facing_stays_so_until_well_turned_away() {
        both(|side| {
            let mut r = Rig::new(side);
            r.feed(&tilted(side, Shape::Open, 0.0), 10);
            r.feed(&tilted(side, Shape::Open, 43.0), 20);
            assert_eq!(
                r.feed(&tilted(side, Shape::Pinch(0.012), 43.0), 20).trigger,
                0.0
            );
        });
    }

    /// Whether the panel is summoned at any time while these joints are held still.
    fn summons(r: &mut Rig, j: &[V3; JOINT_COUNT], head: Head) -> bool {
        let mut fired = false;
        for _ in 0..200 {
            fired |= r.g.step(Some(j), Some(head), &[], DT).summon;
        }
        fired
    }

    #[test]
    fn a_palm_summons_only_when_looked_at_open_and_free() {
        both(|side| {
            let open = palm_up(side, Shape::Open);
            assert!(summons(&mut Rig::new(side), &open, HEAD), "the control");
            let aside = Head {
                forward: V3::new(1.0, 0.0, 0.0),
                ..HEAD
            };
            assert!(!summons(&mut Rig::new(side), &open, aside), "looking away");
            for shape in [Shape::Pinch(0.012), Shape::MiddlePinch(0.012)] {
                let j = palm_up(side, shape);
                assert!(!summons(&mut Rig::new(side), &j, HEAD), "fingers pinched");
            }
            let mut half = open;
            for tip in [MIDDLE_TIP, RING_TIP, LITTLE_TIP] {
                half[tip] = half[tip].lerp(&half[PALM], 0.55);
            }
            assert!(!summons(&mut Rig::new(side), &half, HEAD), "half curled");
        });
    }

    #[test]
    fn a_palm_on_the_move_summons_nothing() {
        let mut r = Rig::new(Side::Right);
        let palm = palm_up(Side::Right, Shape::Open);
        for i in 0..200 {
            // Half a metre a second, to and fro.
            let x = ((i % 36) as f32 - 18.0).abs() * DT * 0.5;
            let j = palm.map(|p| p + V3::new(x, 0.0, 0.0));
            assert!(!r.feed(&j, 1).summon);
        }
    }

    #[test]
    fn a_thumb_on_a_folded_index_finger_is_not_a_pinch() {
        let mut r = Rig::new(Side::Right);
        r.shape(Shape::Open, 10);
        let mut j = ahead(Side::Right, Shape::Open);
        j[INDEX_TIP] = j[PALM] + V3::new(-0.02, -0.04, 0.0);
        j[THUMB_TIP] = j[INDEX_TIP];
        assert!(r.feed(&j, 30).trigger < RELEASE_THRESHOLD);
    }

    #[test]
    fn a_middle_pinch_with_the_index_in_the_way_is_not_the_menu_button() {
        // Index half pinched at the same time, or folded into the palm.
        let mut near = ahead(Side::Right, Shape::MiddlePinch(0.012));
        near[INDEX_TIP] = near[THUMB_TIP] + V3::new(0.027, 0.0, 0.0);
        let mut folded = ahead(Side::Right, Shape::MiddlePinch(0.012));
        folded[INDEX_TIP] = folded[PALM] + V3::new(-0.02, -0.04, 0.0);
        for j in [near, folded] {
            let mut r = Rig::new(Side::Right);
            r.shape(Shape::Open, 10);
            assert!(!(0..60).any(|_| r.feed(&j, 1).menu));
        }
    }

    #[test]
    fn a_pinch_made_at_a_panel_and_drawn_away_is_not_a_press() {
        let mut r = Rig::new(Side::Right);
        r.surfaces = vec![panel()];
        r.feed(&finger(Side::Right, Shape::Open, 0.05), 10);
        r.feed(&finger(Side::Right, Shape::Pinch(0.012), 0.05), 15);
        let out = r.feed(&finger(Side::Right, Shape::Pinch(0.012), 0.3), 15);
        assert_eq!((out.touching, out.trigger), (false, 0.0));
    }

    #[test]
    fn the_ray_is_held_steadier_while_the_fingers_close() {
        let shift = |shape| {
            let mut r = Rig::new(Side::Right);
            r.shape(Shape::Open, 60);
            let before = r.shape(shape, 30).aim_origin;
            let jolted = ahead(Side::Right, shape).map(|p| p + V3::new(0.01, 0.0, 0.0));
            (r.feed(&jolted, 4).aim_origin - before).norm()
        };
        assert!(shift(Shape::Pinch(0.034)) < shift(Shape::Open) * 0.7);
    }

    #[test]
    fn a_bone_row_runs_from_joint_to_joint() {
        let j = ahead(Side::Right, Shape::Open);
        let rows = bone_rows(&j);
        assert_eq!(rows.len(), BONES.len() * 12);
        for (row, (a, b)) in rows.chunks_exact(12).zip(BONES) {
            assert!(row.iter().all(|c| c.is_finite()));
            let mid = V3::new(row[3], row[7], row[11]);
            let y = V3::new(row[1], row[5], row[9]);
            assert!((mid - (j[a] + j[b]) * 0.5).norm() < 1.0e-6);
            assert!((y.norm() - (j[b] - j[a]).norm() * 0.5 - BONE_RADIUS_M).abs() < 1.0e-6);
        }
    }
}
