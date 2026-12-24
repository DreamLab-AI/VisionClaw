extends RefCounted

## Priority-ranked label budget for the headset (ADR-2188 D5, ADR-2186).
##
## Labels are chosen by priority, not by who is closest: the scene gathers
## candidates in front of the eye within LABEL_REACH_M, Rust ranks them
## (`BinaryProtocolClient.rank_labels`: wire centrality, then degree, then id;
## greyed-out and unlabelled nodes dropped), and `select` here takes the pinned
## nodes first, then the ranked ones, skipping any whose title would print over one
## already taken (the collision rule of ADR-2186 D2, on each title's own rectangle).
##
## Budget. The desktop default is 40 overview + 40 cursor + 100 selection
## labels (ADR-2186 D1). The headset's is DEFAULT_BUDGET = 8 ranked labels plus
## up to PINNED_MAX = 4 pinned ones (selected, hovered, one held per hand), so
## the pool stays at the 12 anchors it had before. Legibility sets it: titles are
## about 1.9 cm tall (LABEL_TITLE_PX), and more than about eight of them inside the
## central field of view overlap and stop reading. Draw calls do not: text_batch.gd
## draws them all in one.

const DEFAULT_BUDGET: int = 8
const PINNED_MAX: int = 4
const POOL_SIZE: int = DEFAULT_BUDGET + PINNED_MAX
## Candidates gathered per refresh (nearest within reach, before ranking).
## Wide enough to reach past the nearest cluster of a dense graph.
const CANDIDATES: int = 192
## Reach of the label candidates in world metres, and where their fade starts.
const LABEL_REACH_M: float = 1.5
const LABEL_FULL_M: float = 1.0
## Labelled nodes within this distance turn see-through so labels behind them read
## through the sphere (the pre-ADR-2188 proximity reach); further out they stay opaque.
const SPHERE_FADE_M: float = 0.5
## Candidates outside this half-angle of the view direction are not labelled.
const VIEW_HALF_ANGLE_DEG: float = 55.0
## Average advance of one title character at text scale 1, metres (32 px font at
## 0.6 mm per px), for the collision rectangles.
const TITLE_CHAR_M: float = 0.0105
## Height of its letters (32 px at 0.6 mm per px).
const TITLE_EM_M: float = 0.0192

const TextBatch := preload("res://scripts/text_batch.gd")


## Choose the labelled ids: `pinned` first (always shown, deduplicated, at most
## PINNED_MAX), then `ranked` in order until `budget` ranked labels are taken.
## `rect_for` gives an id's title rectangle (`rect_of`), null when out of view. A ranked
## id that is out of view, or whose title would overlap an earlier one, is skipped. It is
## asked only until the budget is full, so a long candidate list stays cheap. `kept_clear` are
## rectangles of other texts, which a ranked title must not cover either.
static func select(pinned: PackedInt32Array, ranked: PackedInt32Array, budget: int = DEFAULT_BUDGET,
		rect_for: Callable = Callable(), kept_clear: Array[Rect2] = []) -> PackedInt32Array:
	var out := PackedInt32Array()
	var taken: Array[Rect2] = kept_clear.duplicate()
	var used := {}
	for id: int in pinned:
		if out.size() >= PINNED_MAX:
			break
		if used.has(id):
			continue
		used[id] = true
		out.append(id)
		var p: Variant = rect_for.call(id) if rect_for.is_valid() else null
		if p != null:
			taken.append(p)
	var n: int = 0
	for id: int in ranked:
		if n >= budget:
			break
		if used.has(id):
			continue
		if rect_for.is_valid():
			var r: Variant = rect_for.call(id)
			if r == null or taken.any(func(t: Rect2) -> bool: return t.intersects(r)):
				continue
			taken.append(r)
		used[id] = true
		out.append(id)
		n += 1
	return out


## Clear space between a node's sphere and the text above it, metres.
const STAND_OFF_GAP_M: float = 0.006
## Half the height of a title line at text scale 1 (32 px at 0.6 mm per px).
const TITLE_HALF_M: float = 0.0125


## Where a title stands so its own sphere never covers it: above the drawn radius along
## the camera's up, and as far towards the eye as the sphere's near face. `below_m` is
## the room a detail line under the title needs, at text scale 1.
static func stand_off(node: Vector3, radius: float, cam: Transform3D, text_scale: float = 1.0, below_m: float = 0.0) -> Vector3:
	var to_eye: Vector3 = cam.origin - node
	var dist: float = to_eye.length()
	# Never past the eye when a node is touching it.
	var forward: Vector3 = to_eye / dist * minf(radius, dist * 0.5) if dist > 1.0e-4 else Vector3.ZERO
	var lift: float = radius + STAND_OFF_GAP_M + (TITLE_HALF_M + below_m) * text_scale
	return node + forward + cam.basis.y.normalized() * lift


## Merges ranked lists by taking one from each in turn, so no volume crowds out another.
static func interleave(lists: Array) -> PackedInt32Array:
	var out := PackedInt32Array()
	var longest: int = 0
	for l: PackedInt32Array in lists:
		longest = maxi(longest, l.size())
	for i: int in longest:
		for l: PackedInt32Array in lists:
			if i < l.size():
				out.append(l[i])
	return out


## Angular rectangle (radians) of a title of `chars` characters centred at `world_pos`,
## seen from a camera transform; null when that point is behind the eye or outside
## VIEW_HALF_ANGLE_DEG.
static func rect_of(cam: Transform3D, world_pos: Vector3, chars: int, text_scale: float = 1.0) -> Variant:
	return rect_at(cam, world_pos, TITLE_EM_M * text_scale, TITLE_CHAR_M * chars * text_scale, TITLE_HALF_M * 2.0 * text_scale)


## The same for a text of `wide` by `tall` metres whose letters are `letter` high.
static func rect_at(cam: Transform3D, world_pos: Vector3, letter: float, wide: float, tall: float) -> Variant:
	var local: Vector3 = cam.affine_inverse() * world_pos
	var forward: float = -local.z
	if forward <= 1e-4:
		return null
	if local.length() > 0.0 and acos(clampf(forward / local.length(), -1.0, 1.0)) > deg_to_rad(VIEW_HALF_ANGLE_DEG):
		return null
	# As drawn: a text stops growing when the wearer comes near.
	var drawn: float = TextBatch.near_scale(letter, wide, local.length())
	var size := Vector2(atan2(wide * drawn, forward), atan2(tall * drawn, forward))
	return Rect2(Vector2(atan2(local.x, forward), atan2(local.y, forward)) - size * 0.5, size)


## Encode › Labels steps (ADR-2189, audit finding 13). The budget never exceeds
## DEFAULT_BUDGET: the pool and the draw-call worst case are sized for it.
const BUDGET_STEP: int = 2
const TEXT_SCALES: Array[float] = [0.75, 1.0, 1.25, 1.5, 2.0]


static func step_budget(budget: int, up: bool) -> int:
	return clampi(budget + (BUDGET_STEP if up else -BUDGET_STEP), 0, DEFAULT_BUDGET)


static func step_text_scale(scale: float, up: bool) -> float:
	var i: int = _nearest_scale(scale)
	return TEXT_SCALES[clampi(i + (1 if up else -1), 0, TEXT_SCALES.size() - 1)]


## The TEXT_SCALES step nearest `scale` (a stored value from an older build snaps).
static func snap_text_scale(scale: float) -> float:
	return TEXT_SCALES[_nearest_scale(scale)]


static func _nearest_scale(scale: float) -> int:
	var i: int = 0
	for k: int in range(TEXT_SCALES.size()):
		if absf(TEXT_SCALES[k] - scale) < absf(TEXT_SCALES[i] - scale):
			i = k
	return i


## Label opacity by distance: full within LABEL_FULL_M, 0 at LABEL_REACH_M.
static func fade(distance_m: float) -> float:
	return clampf(1.0 - (distance_m - LABEL_FULL_M) / maxf(LABEL_REACH_M - LABEL_FULL_M, 0.001), 0.0, 1.0)
