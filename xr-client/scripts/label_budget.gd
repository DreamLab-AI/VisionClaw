extends RefCounted

## The headset's label budget (ADR-2188 D5, ADR-2186). Which nodes get a title, and where it
## stands, is chosen in Rust (title_pick.rs); this holds the numbers the scene and the panel use.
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
## Reach of the label candidates in world metres, and where their fade starts, in a room of the
## plain width. In a wider one both are as many times further, and a title is written larger with
## the distance, so that it is as large to the eye (`RoomSize.grown`, title_pick.rs).
const LABEL_REACH_M: float = 1.5
const LABEL_FULL_M: float = 1.0
## Labelled nodes within this distance turn see-through so labels behind them read
## through the sphere (the pre-ADR-2188 proximity reach); further out they stay opaque.
const SPHERE_FADE_M: float = 0.5


## Show › Labels & size, its steps (ADR-2189). The budget never exceeds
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


## Label opacity by distance: full within LABEL_FULL_M, 0 at LABEL_REACH_M, in a room `grown`
## times as wide as the plain one.
static func fade(distance_m: float, grown: float = 1.0) -> float:
	return clampf(1.0 - (distance_m / grown - LABEL_FULL_M) / maxf(LABEL_REACH_M - LABEL_FULL_M, 0.001), 0.0, 1.0)
