//! The mark of the open question, or of one that somebody shows the room (ADR-2282, points 5 and
//! 7): a ring at each of its pages, dots with a gap and a "?" where something may be missing, and a
//! "?" beside a recorded link that is in question. Of the two halves beside a proposed step, one that
//! the evidence says is recorded gets nothing: the graph draws it.
//!
//! It reads the nodes the render stores draw already and adds nothing to them. Per frame it costs
//! nothing without an open question. With one, [`Mark::update`] looks up where the question's few
//! nodes are drawn, and builds the buffer again only if one of them moved, came or went.

use visionclaw_candidate::{PageName, Path, Question, QuestionCode, Relation, Subject};

use crate::render_store::RenderStore;
use crate::title_pick::Xf;

type V3 = [f32; 3];

/// A ring is this much wider than its node. The shells round nodes that people of the room hold,
/// and the one of the open menu, end at 1.5 (room_marks.gd), so the two never touch.
pub const RING_OVER_NODE: f32 = 2.0;
/// The least radius of a ring, in metres, so a small node has one too: a little more than the disc of
/// the "?" (`ASK_M`), as at the desk, 2.5 degrees across at two and a half metres, from where a whole
/// box is seen. At 0.022, and still at 0.034, it was lost among 2,000 nodes with their labels.
pub const RING_LEAST_M: f32 = 0.055;
/// Radius of a dot with its rim, to the ring as at the desk: 0.7 degrees across from there.
pub const DOT_M: f32 = 0.016;
/// From dot to dot. The space is wider than the dot, so that a row never runs into a line.
pub const PITCH_M: f32 = 0.042;
/// Dots on each side of the gap. Between nodes far apart they stand further from each other.
pub const DOTS_MOST: usize = 12;
/// Radius of the dark disc with the "?" on it. The sign takes two thirds of it (`candidate_mark.gd`):
/// 1.5 degrees at two and a half metres, where the panel's smallest text has 1.4.
pub const ASK_M: f32 = 0.05;
/// The gap on each side of the "?", from its middle.
pub const GAP_M: f32 = 0.075;
/// A row is bowed by this share of its length. Links are straight, so it never lies on one.
pub const BOW: f32 = 0.12;
/// Floats of one glyph in the MultiMesh buffer: a 3×4 transform and four of custom data.
pub const STRIDE: usize = 16;

/// What a glyph is, as the shader reads it (`candidate_mark.gd`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Ring = 0,
    Dot = 1,
    Ask = 2,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    pub shape: Shape,
    pub at: V3,
    pub radius: f32,
}

/// Where a graph is shown: the store it is packed from, the slot it is packed in, and its place.
pub struct Volume<'a> {
    pub store: &'a RenderStore,
    pub slot: i64,
    pub xf: Xf,
    /// Of an average node, in metres.
    pub node_radius: f32,
    /// The smallest and the largest node, as shares of `node_radius`.
    pub sizes: (f32, f32),
}

/// A page of the question as it is drawn in one volume, in the world.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sight {
    /// Which page of the question.
    pub page: usize,
    pub volume: usize,
    pub at: V3,
    pub node_radius: f32,
}

/// One of the two links that a proposed step would have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Half {
    /// From the first page to the step.
    First,
    /// From the step to the last page.
    Second,
}

/// The half of a missing step that `paths`, the recorded links that led to the question, have. None
/// if they have neither or both, or if it is another question.
pub fn recorded_half(question: &Question, paths: &[Path]) -> Option<Half> {
    let (QuestionCode::StepProposed, [first, step, last]) = (question.code(), question.pages())
    else {
        return None;
    };
    let (name, either_way) = match question.subject() {
        Subject::Relation(Relation::Directed(name)) => (name, false),
        Subject::Relation(Relation::Symmetric(name)) => (name, true),
        _ => return None,
    };
    let has = |from: &PageName, to: &PageName| {
        paths.iter().flat_map(Path::links).any(|link| {
            link.relation == *name
                && ((link.from == *from && link.to == *to)
                    || (either_way && link.from == *to && link.to == *from))
        })
    };
    match (has(first, step), has(step, last)) {
        (true, false) => Some(Half::First),
        (false, true) => Some(Half::Second),
        _ => None,
    }
}

/// What is marked: the kind of question, its pages in their order and then those only its claim
/// names, and the half that is recorded.
#[derive(Debug, PartialEq, Eq)]
struct Asked {
    code: QuestionCode,
    pages: Vec<String>,
    recorded: Option<Half>,
}

/// The nodes that stand for the pages in one volume, and when they were looked up.
#[derive(Debug, PartialEq, Eq)]
struct Found {
    epoch: u64,
    nodes: Vec<Vec<u32>>,
}

#[derive(Debug, Default)]
pub struct Mark {
    asked: Option<Asked>,
    found: Vec<Found>,
    seen: Vec<Sight>,
    /// The next look, kept so that a frame allocates nothing.
    looking: Vec<Sight>,
    buffer: Vec<f32>,
    bounds: Option<(V3, V3)>,
    placed: u64,
    looked_up: u64,
}

impl Mark {
    /// The question to mark, with the recorded links that led to it, or none.
    pub fn set_question(&mut self, question: Option<(&Question, &[Path])>) {
        let asked = question.map(|(q, paths)| {
            let mut pages: Vec<String> = Vec::new();
            for page in q.named_pages() {
                if pages.iter().all(|had| had != page.as_str()) {
                    pages.push(page.as_str().to_string());
                }
            }
            Asked {
                code: q.code(),
                pages,
                recorded: recorded_half(q, paths),
            }
        });
        if asked != self.asked {
            self.asked = asked;
            self.found.clear();
            // Not equal to any look, so the next one places the glyphs.
            self.seen.clear();
            self.buffer.clear();
            self.bounds = None;
        }
    }

    pub fn is_on(&self) -> bool {
        self.asked.is_some()
    }

    /// Follows the drawn nodes. True if [`buffer`](Self::buffer) changed.
    pub fn update(&mut self, volumes: &[Volume]) -> bool {
        let Some(asked) = &self.asked else {
            return false;
        };
        let known = self.found.len() == volumes.len()
            && (self.found.iter().zip(volumes)).all(|(f, v)| f.epoch == v.store.pages_epoch());
        if !known {
            self.found.clear();
            for (i, v) in volumes.iter().enumerate() {
                let same = volumes[..i]
                    .iter()
                    .position(|o| std::ptr::eq(o.store, v.store));
                let nodes = match same {
                    Some(j) => self.found[j].nodes.clone(),
                    None => {
                        self.looked_up += 1;
                        v.store.nodes_of_pages(&asked.pages)
                    }
                };
                self.found.push(Found {
                    epoch: v.store.pages_epoch(),
                    nodes,
                });
            }
        }
        self.looking.clear();
        for (volume, (v, found)) in volumes.iter().zip(&self.found).enumerate() {
            for (page, nodes) in found.nodes.iter().enumerate() {
                let drawn = nodes
                    .iter()
                    .find(|&&id| v.store.is_itself_drawn(v.slot, id));
                let Some((&id, at)) =
                    drawn.and_then(|id| Some((id, v.store.drawn_position_of(*id)?)))
                else {
                    continue;
                };
                self.looking.push(Sight {
                    page,
                    volume,
                    at: placed(&v.xf, at),
                    node_radius: v.node_radius * v.store.drawn_scale_of(id, v.sizes.0, v.sizes.1),
                });
            }
        }
        if self.looking == self.seen {
            return false;
        }
        std::mem::swap(&mut self.looking, &mut self.seen);
        self.placed += 1;
        let glyphs = glyphs(asked.code, asked.pages.len(), asked.recorded, &self.seen);
        self.bounds = bounds(&glyphs);
        self.buffer.clear();
        for g in &glyphs {
            let (r, [x, y, z]) = (g.radius, g.at);
            let transform = [r, 0.0, 0.0, x, 0.0, r, 0.0, y, 0.0, 0.0, r, z];
            self.buffer.extend(transform);
            self.buffer.extend([g.shape as u8 as f32, 0.0, 0.0, 0.0]);
        }
        true
    }

    /// [`STRIDE`] floats for each glyph.
    pub fn buffer(&self) -> &[f32] {
        &self.buffer
    }

    /// The box round all glyphs, whichever way they face.
    pub fn bounds(&self) -> Option<(V3, V3)> {
        self.bounds
    }

    /// How many of the question's pages are marked, and how many it has.
    pub fn pages_marked(&self) -> (usize, usize) {
        let of = self.asked.as_ref().map_or(0, |asked| asked.pages.len());
        let marked = (0..of).filter(|&p| self.seen.iter().any(|s| s.page == p));
        (marked.count(), of)
    }

    /// Times the glyphs were placed.
    pub fn times_placed(&self) -> u64 {
        self.placed
    }

    /// Times the names of a store were searched.
    pub fn times_looked_up(&self) -> u64 {
        self.looked_up
    }
}

fn placed(t: &Xf, p: V3) -> V3 {
    std::array::from_fn(|i| {
        t[i * 4] * p[0] + t[i * 4 + 1] * p[1] + t[i * 4 + 2] * p[2] + t[i * 4 + 3]
    })
}

pub fn ring_radius(node_radius: f32) -> f32 {
    (node_radius * RING_OVER_NODE).max(RING_LEAST_M)
}

/// The glyphs for a question of `pages` pages whose drawn ones are `seen`. `recorded` is the half of
/// a missing step that is a link already.
pub fn glyphs(
    code: QuestionCode,
    pages: usize,
    recorded: Option<Half>,
    seen: &[Sight],
) -> Vec<Glyph> {
    let rings = seen.iter().map(|s| Glyph {
        shape: Shape::Ring,
        at: s.at,
        radius: ring_radius(s.node_radius),
    });
    let mut out: Vec<Glyph> = rings.collect();
    let last = pages.saturating_sub(1);
    let rows: &[(usize, usize)] = match code {
        QuestionCode::ConflictOnRelation | QuestionCode::ConflictOnText => &[],
        // Without its step in the graph, what may be missing is still between the ends.
        QuestionCode::StepProposed if seen.iter().any(|s| s.page == 1) => match recorded {
            Some(Half::First) => &[(1, 2)],
            Some(Half::Second) => &[(0, 1)],
            None => &[(0, 1), (1, 2)],
        },
        QuestionCode::StepProposed
        | QuestionCode::StepUnknown
        | QuestionCode::LinkUnstated
        | QuestionCode::LinkNamed
        | QuestionCode::ChainUnstated
        | QuestionCode::ChainNamed => &[(0, last)],
        QuestionCode::RecordedLink => {
            if let Some((a, b)) = ends(seen, 0, last) {
                let up = beside(a.at, b.at);
                out.push(ask(add(middle(a.at, b.at), up, GAP_M)));
            }
            &[]
        }
    };
    for &(from, to) in rows {
        if let Some((a, b)) = ends(seen, from, to) {
            row(&a, &b, &mut out);
        }
    }
    out
}

/// Both ends as they are drawn, in one volume if there is one that has both.
fn ends(seen: &[Sight], from: usize, to: usize) -> Option<(Sight, Sight)> {
    let of = |page: usize| seen.iter().filter(move |s| s.page == page);
    let together = of(from).find_map(|a| of(to).find(|b| b.volume == a.volume).map(|b| (*a, *b)));
    together.or_else(|| Some((*of(from).next()?, *of(to).next()?)))
}

/// Dots from ring to ring along a bow, with a "?" in the wide gap at its top.
fn row(a: &Sight, b: &Sight, out: &mut Vec<Glyph>) {
    let up = beside(a.at, b.at);
    let long = dist(a.at, b.at);
    // A parabola: 0 at the ends and `BOW` of the length in the middle.
    let on_bow = |t: f32| add(mix(a.at, b.at, t), up, 4.0 * BOW * long * t * (1.0 - t));
    let (ring_a, ring_b) = (ring_radius(a.node_radius), ring_radius(b.node_radius));
    let clear = ring_a.max(ring_b) + GAP_M;
    // Where the rings leave no room between them the "?" stands over both.
    let top = if 0.5 * long < clear {
        add(middle(a.at, b.at), up, clear)
    } else {
        on_bow(0.5)
    };
    out.push(ask(top));
    for (ring, from_a) in [(ring_a, true), (ring_b, false)] {
        let free = 0.5 * long - GAP_M - ring;
        let dots = ((free / PITCH_M).max(0.0) as usize).min(DOTS_MOST);
        for i in 0..dots {
            let along = (ring + free * (i as f32 + 0.5) / dots as f32) / long;
            out.push(Glyph {
                shape: Shape::Dot,
                at: on_bow(if from_a { along } else { 1.0 - along }),
                radius: DOT_M,
            });
        }
    }
}

fn ask(at: V3) -> Glyph {
    Glyph {
        shape: Shape::Ask,
        at,
        radius: ASK_M,
    }
}

/// Upwards, square to the line from `a` to `b`; to the side of a line that is upright.
fn beside(a: V3, b: V3) -> V3 {
    /// A line this close to upright has no "above" to speak of.
    const UPRIGHT: f32 = 0.98;
    let long = dist(a, b).max(f32::EPSILON);
    let along: V3 = std::array::from_fn(|i| (b[i] - a[i]) / long);
    let want = if along[1].abs() > UPRIGHT {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let share: f32 = (0..3).map(|i| want[i] * along[i]).sum();
    let square = add(want, along, -share);
    let size = dist(square, [0.0; 3]);
    std::array::from_fn(|i| square[i] / size)
}

fn bounds(glyphs: &[Glyph]) -> Option<(V3, V3)> {
    // A glyph is a square that turns with the eye: its corners reach this far.
    let reach = |g: &Glyph| g.radius * std::f32::consts::SQRT_2;
    glyphs.iter().fold(None, |so_far: Option<(V3, V3)>, g| {
        let low: V3 = std::array::from_fn(|i| g.at[i] - reach(g));
        let high: V3 = std::array::from_fn(|i| g.at[i] + reach(g));
        Some(match so_far {
            None => (low, high),
            Some((l, h)) => (
                std::array::from_fn(|i| l[i].min(low[i])),
                std::array::from_fn(|i| h[i].max(high[i])),
            ),
        })
    })
}

fn add(p: V3, along: V3, by: f32) -> V3 {
    std::array::from_fn(|i| p[i] + along[i] * by)
}

fn mix(a: V3, b: V3, t: f32) -> V3 {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn middle(a: V3, b: V3) -> V3 {
    mix(a, b, 0.5)
}

fn dist(a: V3, b: V3) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}
