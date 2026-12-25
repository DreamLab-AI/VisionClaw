//! Which nodes carry a title, and where the title stands (ADR-2188 D5, ADR-2186).
//!
//! Titles go by priority, not by who is closest. In every shown volume the nodes within reach
//! of the eye are ranked (centrality, then degree, then id; greyed and unnamed ones dropped).
//! The pinned nodes come first and are always titled; then the marked ones of a query, then the
//! focused volume's, then the other volumes' in turn. A ranked title that is out of view, or
//! would print over one already taken or over another text, is passed over.
//!
//! The scene asks for this four times a second with some 500 candidates. In GDScript that was
//! several milliseconds in one step, so the whole choice is made here.

// gdext's #[godot_api] expands to closures returning its own CallError
// (176 bytes); that generated code is outside this crate's control.
#![allow(clippy::result_large_err)]

use std::collections::HashSet;

#[cfg(not(test))]
use godot::prelude::*;

#[cfg(not(test))]
use crate::binary_protocol::BinaryProtocolClient;
use crate::render_store::RenderStore;

/// Pinned titles at most: selected, hovered and one held in each hand.
pub const PINNED_MAX: usize = 4;
/// Candidates of a volume, the nearest within reach, before they are ranked. Wide enough to
/// reach past the nearest cluster of a dense graph.
pub const CANDIDATES: usize = 192;
/// Nodes further than this from the direction of view get no ranked title.
pub const VIEW_HALF_ANGLE_DEG: f32 = 55.0;
/// Average advance of one character of a title at text scale 1, in metres (32 px at 0.6 mm).
pub const TITLE_CHAR_M: f32 = 0.0105;
/// Height of its letters.
pub const TITLE_EM_M: f32 = 0.0192;
/// Half the height of its line.
pub const TITLE_HALF_M: f32 = 0.0125;
/// Clear space between a node's sphere and the text above it, in metres.
pub const STAND_OFF_GAP_M: f32 = 0.006;
/// Limits of a text's size as seen, in radians, as `text_batch.gd` has them.
const TALL_RAD: f32 = 0.0436;
const WIDE_RAD: f32 = 0.436;
const READABLE_RAD: f32 = 0.021;

type V3 = [f32; 3];
/// Row-major 3x4: basis rows, origin in the fourth column.
pub type Xf = [f32; 12];

fn at(t: &Xf, p: V3) -> V3 {
    std::array::from_fn(|i| {
        t[i * 4] * p[0] + t[i * 4 + 1] * p[1] + t[i * 4 + 2] * p[2] + t[i * 4 + 3]
    })
}

fn len(v: V3) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

/// Up to this far off a title has its own size (`LabelBudget.LABEL_FULL_M`).
pub const FULL_SIZE_M: f32 = 1.0;

/// The eye, and the size of text the wearer chose.
pub struct View {
    pub eye: Xf,
    /// World space into the eye's.
    pub inv: Xf,
    pub text_scale: f32,
    /// How many times wider than the smallest room the one is that the wearer stands in, 1 or
    /// more (`RoomSize.grown`). A title may grow by as much.
    pub grown: f32,
}

impl View {
    /// How many times its own size a title is written for a node `dist` metres off. Past
    /// [`FULL_SIZE_M`] it keeps the size it had there to the eye, until it is as many times
    /// further as the room is wider: a name in a large room reads as in the smallest.
    pub fn title_scale(&self, dist: f32) -> f32 {
        self.text_scale * (dist / FULL_SIZE_M).clamp(1.0, self.grown.max(1.0))
    }
}

/// A text's place in the view, in radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub wide: f32,
    pub tall: f32,
}

impl Rect {
    /// Touching edges do not count, as in Godot's `Rect2.intersects`.
    fn covers(&self, o: &Rect) -> bool {
        self.x < o.x + o.wide
            && o.x < self.x + self.wide
            && self.y < o.y + o.tall
            && o.y < self.y + self.tall
    }
}

/// What is left of a text's own size at `dist` metres: `near_scale` of `text_batch.gd`.
pub fn near_scale(letter: f32, wide: f32, dist: f32) -> f32 {
    let of = |rad: f32, size: f32| rad * dist / size.max(1e-6);
    of(TALL_RAD, letter)
        .min(of(WIDE_RAD, wide))
        .max(of(READABLE_RAD, letter))
        .min(1.0)
}

/// Where a text of `wide` by `tall` metres prints, whose letters are `letter` high and whose
/// middle is at `p`. None behind the eye or outside [`VIEW_HALF_ANGLE_DEG`].
pub fn text_rect(view: &View, p: V3, letter: f32, wide: f32, tall: f32) -> Option<Rect> {
    let local = at(&view.inv, p);
    let (ahead, dist) = (-local[2], len(local));
    if ahead <= 1e-4 || (ahead / dist).clamp(-1.0, 1.0).acos() > VIEW_HALF_ANGLE_DEG.to_radians() {
        return None;
    }
    let drawn = near_scale(letter, wide, dist);
    let (w, h) = ((wide * drawn).atan2(ahead), (tall * drawn).atan2(ahead));
    Some(Rect {
        x: local[0].atan2(ahead) - w * 0.5,
        y: local[1].atan2(ahead) - h * 0.5,
        wide: w,
        tall: h,
    })
}

/// Where a title stands so that its own sphere never covers it: above the drawn radius along
/// the eye's up, and as far towards the eye as the sphere's near face. `scale` is the title's.
pub fn stand_off(view: &View, node: V3, radius: f32, scale: f32) -> V3 {
    let e = &view.eye;
    let to_eye = [e[3] - node[0], e[7] - node[1], e[11] - node[2]];
    let dist = len(to_eye);
    // Never past the eye when a node is touching it.
    let forward = if dist > 1.0e-4 {
        radius.min(dist * 0.5) / dist
    } else {
        0.0
    };
    let up = [e[1], e[5], e[9]];
    let lift = (radius + STAND_OFF_GAP_M + TITLE_HALF_M * scale) / len(up).max(1e-6);
    std::array::from_fn(|i| node[i] + to_eye[i] * forward + up[i] * lift)
}

/// A shown volume.
pub struct Volume<'a> {
    pub store: &'a RenderStore,
    /// Its nodes' space into the world.
    pub xf: Xf,
    pub node_radius: f32,
    /// Its candidates in order of rank.
    pub ranked: Vec<u32>,
}

/// A node with a title: the index of its volume, its id and where the title stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Title {
    pub volume: usize,
    pub id: u32,
    pub at: V3,
    pub pinned: bool,
    /// How many times its own size it is written.
    pub scale: f32,
}

/// What `pick` goes by besides the volumes. Nodes are (index of the volume, id).
pub struct Wish<'a> {
    pub pinned: &'a [(usize, u32)],
    /// Before every ranked one: the marked nodes of a query.
    pub marked: &'a [(usize, u32)],
    /// Volume 0 is the focused one and goes before the others, which take turns.
    pub first_leads: bool,
    /// How many titles besides the pinned ones.
    pub budget: usize,
    /// The smallest and the largest node, as shares of `node_radius`.
    pub sizes: (f32, f32),
}

/// The titles to show, the pinned ones first. `taken` are the places of other texts.
pub fn pick(view: &View, volumes: &[Volume], wish: &Wish, mut taken: Vec<Rect>) -> Vec<Title> {
    let place = |volume: usize, id: u32| -> (V3, f32, Option<Rect>) {
        let v = &volumes[volume];
        let node = at(&v.xf, v.store.position_of(id));
        let radius = v.node_radius * v.store.drawn_scale_of(id, wish.sizes.0, wish.sizes.1);
        let scale = view.title_scale(len(at(&view.inv, node)));
        let p = stand_off(view, node, radius, scale);
        let chars = v.store.label_of(id).chars().count();
        let wide = TITLE_CHAR_M * chars as f32 * scale;
        let rect = text_rect(
            view,
            p,
            TITLE_EM_M * scale,
            wide,
            TITLE_HALF_M * 2.0 * scale,
        );
        (p, scale, rect)
    };
    let mut out: Vec<Title> = Vec::new();
    let mut used: HashSet<(usize, u32)> = HashSet::new();
    for &(volume, id) in wish.pinned {
        if out.len() >= PINNED_MAX {
            break;
        }
        if volume < volumes.len() && used.insert((volume, id)) {
            let (p, scale, rect) = place(volume, id);
            taken.extend(rect);
            out.push(Title {
                volume,
                id,
                at: p,
                pinned: true,
                scale,
            });
        }
    }
    let lead = usize::from(wish.first_leads).min(volumes.len());
    let longest = volumes.iter().map(|v| v.ranked.len()).max().unwrap_or(0);
    let of = |range: std::ops::Range<usize>, rank: usize| {
        range.filter_map(move |v| volumes[v].ranked.get(rank).map(|&id| (v, id)))
    };
    let order = wish
        .marked
        .iter()
        .copied()
        .filter(|&(v, _)| v < volumes.len())
        .chain((0..longest).flat_map(|rank| of(0..lead, rank)))
        .chain((0..longest).flat_map(|rank| of(lead..volumes.len(), rank)));
    let most = out.len() + wish.budget;
    for (volume, id) in order {
        if out.len() >= most {
            break;
        }
        if used.contains(&(volume, id)) {
            continue;
        }
        let (p, scale, Some(rect)) = place(volume, id) else {
            continue;
        };
        if taken.iter().any(|t| t.covers(&rect)) {
            continue;
        }
        taken.push(rect);
        used.insert((volume, id));
        out.push(Title {
            volume,
            id,
            at: p,
            pinned: false,
            scale,
        });
    }
    out
}

/// The choice as the scene asks for it. `TitlePicker.new()`.
#[cfg(not(test))]
#[derive(GodotClass)]
#[class(base = RefCounted)]
pub struct TitlePicker {
    base: Base<RefCounted>,
    titles: Vec<Title>,
}

#[cfg(not(test))]
#[godot_api]
impl IRefCounted for TitlePicker {
    fn init(base: Base<RefCounted>) -> Self {
        Self {
            base,
            titles: Vec::new(),
        }
    }
}

#[cfg(not(test))]
fn pairs(flat: &PackedInt32Array) -> Vec<(usize, u32)> {
    let whole = flat.as_slice().chunks_exact(2);
    whole
        .filter(|p| p[0] >= 0 && p[1] >= 0)
        .map(|p| (p[0] as usize, p[1] as u32))
        .collect()
}

#[cfg(not(test))]
#[godot_api]
impl TitlePicker {
    /// Chooses the titles and says how many. For each shown volume, the focused one first,
    /// `clients` has its `BinaryProtocolClient`, `xfs` its nodes' `Transform3D` into the world,
    /// `masks` its classes and `radii` its base node radius; `sizes` are the smallest and largest
    /// node as shares of that. `pinned` and `marked` hold two ints a node: index of the volume
    /// and id. `reach` is how far from the eye a ranked node may be, in metres, and `grown` how
    /// many times wider than the smallest room the wearer's is ([`View::title_scale`]). `texts` are the
    /// other texts to keep clear of, six floats each: middle, height of a letter, width, height.
    #[func]
    #[allow(clippy::too_many_arguments)]
    fn pick(
        &mut self,
        clients: VariantArray,
        xfs: VariantArray,
        masks: PackedInt64Array,
        radii: PackedFloat32Array,
        sizes: Vector2,
        pinned: PackedInt32Array,
        marked: PackedInt32Array,
        first_leads: bool,
        budget: i64,
        reach: f32,
        eye: Transform3D,
        text_scale: f32,
        grown: f32,
        texts: PackedFloat32Array,
    ) -> i64 {
        self.titles.clear();
        let view = View {
            eye: crate::link_packer::rows12(&eye),
            inv: crate::link_packer::rows12(&eye.affine_inverse()),
            text_scale,
            grown,
        };
        let owners: Vec<Option<Gd<BinaryProtocolClient>>> = clients
            .iter_shared()
            .map(|v| v.try_to::<Gd<BinaryProtocolClient>>().ok())
            .collect();
        let binds: Vec<GdRef<BinaryProtocolClient>> =
            owners.iter().flatten().map(|g| g.bind()).collect();
        // One that is missing would shift the indices of those after it.
        if binds.len() != owners.len() || masks.len() < binds.len() || radii.len() < binds.len() {
            return 0;
        }
        let mut volumes: Vec<Volume> = Vec::with_capacity(binds.len());
        for (i, client) in binds.iter().enumerate() {
            let Some(xf) = xfs.get(i).and_then(|v| v.try_to::<Transform3D>().ok()) else {
                return 0;
            };
            // The reach is in the world's metres; the nodes' space is scaled to fit its box.
            let scale = xf.basis.col_a().length().max(1.0e-6);
            let near = xf.affine_inverse() * eye.origin;
            volumes.push(Volume {
                store: client.render_store(),
                xf: crate::link_packer::rows12(&xf),
                node_radius: radii.as_slice()[i],
                ranked: client.title_candidates(near, reach / scale, masks.as_slice()[i]),
            });
        }
        let taken = texts
            .as_slice()
            .chunks_exact(6)
            .filter_map(|t| text_rect(&view, [t[0], t[1], t[2]], t[3], t[4], t[5]))
            .collect();
        let wish = Wish {
            pinned: &pairs(&pinned),
            marked: &pairs(&marked),
            first_leads,
            budget: budget.max(0) as usize,
            sizes: (sizes.x, sizes.y),
        };
        self.titles = pick(&view, &volumes, &wish, taken);
        self.titles.len() as i64
    }

    /// Of the last choice: the index of each title's volume.
    #[func]
    fn volumes(&self) -> PackedInt32Array {
        self.titles.iter().map(|t| t.volume as i32).collect()
    }

    /// The nodes' ids.
    #[func]
    fn ids(&self) -> PackedInt32Array {
        self.titles.iter().map(|t| t.id as i32).collect()
    }

    /// Where the titles stand.
    #[func]
    fn places(&self) -> PackedVector3Array {
        self.titles
            .iter()
            .map(|t| Vector3::new(t.at[0], t.at[1], t.at[2]))
            .collect()
    }

    /// How many times its own size each title is written.
    #[func]
    fn scales(&self) -> PackedFloat32Array {
        self.titles.iter().map(|t| t.scale).collect()
    }

    /// How many are pinned: they are the first ones.
    #[func]
    fn pinned_count(&self) -> i64 {
        self.titles.iter().filter(|t| t.pinned).count() as i64
    }

    /// [`near_scale`], for the test that holds it against `text_batch.gd`.
    #[func]
    fn near_scale(letter: f32, wide: f32, dist: f32) -> f32 {
        near_scale(letter, wide, dist)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: Xf = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    /// An eye at the origin that looks down -Z.
    const VIEW: View = View {
        eye: ONE,
        inv: ONE,
        text_scale: 1.0,
        grown: 1.0,
    };

    /// Nodes 1.. at these places, each named with twelve letters: about 12.6 cm by 2.5 cm.
    fn store(places: &[V3]) -> RenderStore {
        let mut s = RenderStore::new();
        for (i, &p) in places.iter().enumerate() {
            let id = i as u32 + 1;
            s.upsert(id, p, 0, 0.0, 0.0);
            s.set_meta(
                id,
                String::new(),
                "abcdefghijkl".into(),
                String::new(),
                String::new(),
            );
        }
        s
    }

    fn volume<'a>(store: &'a RenderStore, ranked: &[u32]) -> Volume<'a> {
        Volume {
            store,
            xf: ONE,
            node_radius: 0.01,
            ranked: ranked.to_vec(),
        }
    }

    fn wish<'a>(pinned: &'a [(usize, u32)], budget: usize) -> Wish<'a> {
        Wish {
            pinned,
            marked: &[],
            first_leads: true,
            budget,
            sizes: (0.7, 1.9),
        }
    }

    fn chosen(titles: &[Title]) -> Vec<(usize, u32)> {
        titles.iter().map(|t| (t.volume, t.id)).collect()
    }

    /// `n` nodes one above the other, clear of each other and in view.
    fn column(n: usize) -> Vec<V3> {
        (0..n).map(|i| [0.0, i as f32 * 0.1 - 0.4, -1.0]).collect()
    }

    #[test]
    fn pinned_come_first_then_rank_order_up_to_the_budget() {
        let s = store(&column(8));
        let v = [volume(&s, &[3, 1, 4, 2, 5])];
        let out = pick(&VIEW, &v, &wish(&[(0, 8), (0, 7)], 3), Vec::new());
        assert_eq!(chosen(&out), [(0, 8), (0, 7), (0, 3), (0, 1), (0, 4)]);
        assert_eq!(out.iter().filter(|t| t.pinned).count(), 2);
    }

    #[test]
    fn a_pinned_node_counts_once_and_pins_are_capped() {
        let s = store(&column(8));
        let v = [volume(&s, &[5, 1, 2])];
        let pinned = [(0, 5), (0, 5), (0, 6), (0, 7), (0, 8), (0, 3)];
        let out = pick(&VIEW, &v, &wish(&pinned, 2), Vec::new());
        assert_eq!(
            chosen(&out),
            [(0, 5), (0, 6), (0, 7), (0, 8), (0, 1), (0, 2)]
        );
    }

    #[test]
    fn a_title_over_an_earlier_one_or_out_of_view_is_passed_over() {
        let s = store(&[
            [0.0, 0.0, -1.0],
            [0.1, 0.0, -1.0],  // over 1
            [0.4, 0.01, -1.0], // over the pinned 6
            [0.0, 0.0, 2.0],   // behind the eye
            [0.1, 0.04, -1.0], // a line above 1
            [0.5, 0.0, -1.0],
            [5.0, 0.0, -1.0], // far to the side
        ]);
        let v = [volume(&s, &[1, 2, 3, 4, 7, 5])];
        let out = pick(&VIEW, &v, &wish(&[(0, 6)], 8), Vec::new());
        assert_eq!(chosen(&out), [(0, 6), (0, 1), (0, 5)]);
    }

    #[test]
    fn a_ranked_title_keeps_clear_of_other_texts_and_a_pinned_one_does_not() {
        let s = store(&column(3));
        let v = [volume(&s, &[1, 2, 3])];
        let over = |id: u32| {
            let p = stand_off(&VIEW, s.position_of(id), 0.01, 1.0);
            text_rect(&VIEW, p, 0.02, 0.1, 0.02).unwrap()
        };
        let taken = vec![over(1), over(2)];
        assert_eq!(
            chosen(&pick(&VIEW, &v, &wish(&[], 3), taken.clone())),
            [(0, 3)]
        );
        assert_eq!(
            chosen(&pick(&VIEW, &v, &wish(&[(0, 1)], 3), taken)),
            [(0, 1), (0, 3)]
        );
    }

    #[test]
    fn the_marked_go_first_then_the_focused_volume_and_the_others_take_turns() {
        let places = column(9);
        let s = store(&places);
        let vols = [
            volume(&s, &[1, 2]),
            volume(&s, &[3, 4]),
            volume(&s, &[5, 6]),
        ];
        let mut w = wish(&[], 8);
        w.marked = &[(1, 9)];
        let out = pick(&VIEW, &vols, &w, Vec::new());
        let order = [(1, 9), (0, 1), (0, 2), (1, 3), (2, 5), (1, 4), (2, 6)];
        assert_eq!(chosen(&out), order);
        w.first_leads = false;
        w.marked = &[];
        let out = pick(&VIEW, &vols, &w, Vec::new());
        let order = [(0, 1), (1, 3), (2, 5), (0, 2), (1, 4), (2, 6)];
        assert_eq!(chosen(&out), order);
    }

    #[test]
    fn a_node_of_a_volume_that_is_not_shown_is_left_out() {
        let s = store(&column(2));
        let v = [volume(&s, &[1])];
        let mut w = wish(&[(3, 1)], 2);
        w.marked = &[(9, 1)];
        assert_eq!(chosen(&pick(&VIEW, &v, &w, Vec::new())), [(0, 1)]);
        assert!(pick(&VIEW, &[], &w, Vec::new()).is_empty());
    }

    #[test]
    fn a_text_is_measured_as_an_angle_and_stops_growing_near_the_eye() {
        let wide = |x: f32, z: f32| text_rect(&VIEW, [x, 0.0, z], TITLE_EM_M, 0.1, 0.025).unwrap();
        let (near, far) = (wide(0.2, -1.0), wide(0.4, -2.0));
        let middle = |r: Rect| r.x + r.wide * 0.5;
        assert!((middle(near) - middle(far)).abs() < 1e-5, "one direction");
        assert!(near.wide > far.wide * 1.5);
        assert!(wide(0.0, -0.1).wide < wide(0.0, -2.0).wide * 9.0);
    }

    #[test]
    fn a_title_stands_clear_of_its_own_sphere_and_nearer_the_eye() {
        let node = [0.1, -0.1, -1.0];
        for r in [0.004, 0.03, 0.057] {
            let p = stand_off(&VIEW, node, r, 1.0);
            // The way towards the eye goes up a little too.
            assert!(p[1] - node[1] - TITLE_HALF_M > r, "radius {r}");
            assert!(len(p) < len(node));
        }
        assert!(stand_off(&VIEW, [0.0; 3], 0.03, 1.0)
            .iter()
            .all(|c| c.is_finite()));
    }

    #[test]
    fn a_title_in_a_room_ten_times_wider_is_as_large_to_the_eye_as_in_the_smallest() {
        let view = |grown: f32| View { grown, ..VIEW };
        let seen = |v: &View, dist: f32| v.title_scale(dist) / dist;
        for near in [0.2, 0.9, 1.0] {
            assert_eq!(view(10.0).title_scale(near), 1.0, "near ones do not grow");
        }
        for far in [1.0, 2.0, 5.0, 10.0] {
            assert!(
                (seen(&view(10.0), far) - seen(&VIEW, 1.0)).abs() < 1e-5,
                "{far} m"
            );
        }
        assert!((seen(&view(10.0), 15.0) - seen(&VIEW, 1.5)).abs() < 1e-5);
        assert_eq!(VIEW.title_scale(1.5), 1.0, "the smallest room is as it was");
        assert_eq!(view(0.1).title_scale(1.5), 1.0);

        // Two nodes 0.8 m apart, 10 m off: their titles, 1.3 m wide there, would overprint.
        let s = store(&[[0.0, 0.0, -10.0], [0.8, 0.0, -10.0], [0.0, 1.0, -10.0]]);
        let v = [volume(&s, &[1, 2, 3])];
        let out = pick(&view(10.0), &v, &wish(&[], 8), Vec::new());
        assert_eq!(chosen(&out), [(0, 1), (0, 3)]);
        assert!((out[0].scale - 10.0).abs() < 1e-5);
        // It stands as far above the sphere as its own half line.
        assert!(out[0].at[1] > 0.01 + 10.0 * TITLE_HALF_M);
    }
}
