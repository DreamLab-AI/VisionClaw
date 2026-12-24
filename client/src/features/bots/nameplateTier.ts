/**
 * Agent nameplate level of detail (W3D), kept from the retired BotsNode; used by AgentNameplate.
 *
 * Nameplate level-of-detail tiers (W3D). A 3-line HTML nameplate per agent
 * overlaps illegibly once ~19 agents cluster, so each agent's label is gated to
 * one of three tiers by camera distance:
 *   - 'full'   3-line nameplate (name / type / status|health)
 *   - 'name'   single name line
 *   - 'hidden' no nameplate
 */
export type NameplateTier = 'full' | 'name' | 'hidden';

export interface NameplateTierOpts {
  /** D1 — camera distance under which the full nameplate shows. */
  fullDistance: number;
  /** D2 — camera distance under which the name-only line shows; hidden beyond it. */
  nameDistance: number;
  /** Fractional dead-band applied to BOTH boundaries (0.1 = ±10%). */
  hysteresis: number;
  /** Pin to 'full' regardless of distance (hovered / selected / queen). */
  forceFull?: boolean;
  /** Screen-density guard: cap a would-be 'full' tier at 'name' (never overrides
   *  forceFull). Set when too many agents crowd the near field. */
  capName?: boolean;
  /** Few enough agents to name them all: at any distance the name stays (never 'hidden'). */
  keepName?: boolean;
}

/**
 * Pure distance→tier classifier with directional hysteresis. A label only
 * *promotes* (richer tier) once distance drops below boundary·(1−h) and only
 * *demotes* once it rises above boundary·(1+h); inside a dead-band it holds
 * prevTier, so an agent sitting on a boundary never flickers frame-to-frame.
 * Assumes fullDistance < nameDistance with non-overlapping bands (guaranteed by
 * the 2.25× spacing the caller uses against the ±10% band).
 */
export function computeNameplateTier(
  distance: number,
  prevTier: NameplateTier,
  opts: NameplateTierOpts,
): NameplateTier {
  if (opts.forceFull) return 'full';

  const { fullDistance: d1, nameDistance: d2, hysteresis: h } = opts;
  const d1Lo = d1 * (1 - h);
  const d1Hi = d1 * (1 + h);
  const d2Lo = d2 * (1 - h);
  const d2Hi = d2 * (1 + h);

  let tier: NameplateTier;
  if (distance < d1Lo) {
    tier = 'full';
  } else if (distance >= d2Hi) {
    tier = 'hidden';
  } else if (distance >= d1Hi && distance < d2Lo) {
    tier = 'name';
  } else if (distance < d1Hi) {
    // Dead-band around D1: hold full↔name.
    tier = prevTier === 'full' ? 'full' : 'name';
  } else {
    // Dead-band around D2 (d2Lo ≤ distance < d2Hi): hold name↔hidden.
    tier = prevTier === 'hidden' ? 'hidden' : 'name';
  }

  if (opts.capName && tier === 'full') tier = 'name';
  if (opts.keepName && tier === 'hidden') tier = 'name';
  return tier;
}

/** Spacing of the name-only band relative to the full-nameplate distance (D1):
 *  D2 = D1 × this. 2.25× turns the default 40u full radius into a ~90u name band. */
export const NAMEPLATE_NAME_DISTANCE_FACTOR = 2.25;
/** ±10% hysteresis dead-band on each LOD boundary. */
export const NAMEPLATE_HYSTERESIS = 0.1;
/** More than this many agents inside D1 → non-queen/non-hovered agents drop to
 *  name-only (near-field declutter). */
export const NAMEPLATE_DENSITY_LIMIT = 8;

/**
 * Frame-shared near-field agent tally. Every nameplate increments `accum` when it
 * sits within D1 of the camera; all nodes read `published`, which holds LAST
 * frame's total. This is intentionally ONE FRAME STALE — R3F runs each node's
 * useFrame sequentially with no barrier, so a live count would depend on render
 * order and could itself induce flicker. The ±1-frame lag is imperceptible at
 * 60fps and the crowded state is stable while a swarm stays clustered.
 */
const nameplateDensity = { frameTime: -1, accum: 0, published: 0 };

export function tickNameplateDensity(frameTime: number, withinFull: boolean): number {
  if (frameTime !== nameplateDensity.frameTime) {
    // First node of a new frame: publish the previous tally, reset the accumulator.
    nameplateDensity.published = nameplateDensity.accum;
    nameplateDensity.accum = 0;
    nameplateDensity.frameTime = frameTime;
  }
  if (withinFull) nameplateDensity.accum += 1;
  return nameplateDensity.published;
}

/** A nameplate on screen: the point it stands on and its text width, in CSS px. */
export interface NameplateBox { id: number; x: number; y: number; width: number }

/** The space the selected node's name and its lines take on screen, in CSS px of the canvas. */
export interface FocusLabelBox { left: number; right: number; top: number; bottom: number }
let focusLabel: FocusLabelBox | null = null;
/** The labels say where the selected node's block stands (null: it has none), so that no agent's name covers it. */
export function reserveFocusLabel(box: FocusLabelBox | null): void { focusLabel = box; }

/** Height of one name line with its padding, in CSS px. */
export const NAMEPLATE_LINE_PX = 18;
/** Clear space between the marker's top and its nameplate, in CSS px. */
export const NAMEPLATE_GAP_PX = 6;

/** Where the labels of the graph stand (x0, y0, x1, y1 each, CSS px), as of their last layout. */
const labels = { boxes: new Float32Array(256), count: 0, version: 0, seen: 0 };
/** Whether any agent has a name on screen; the labels need not report themselves otherwise. */
export const nameplatesStand = (): boolean => plates.count > 0;
export function reserveLabelsBegin(): void { labels.count = 0; }
export function reserveLabel(x0: number, y0: number, x1: number, y1: number): void {
  const at = labels.count * 4;
  if (at + 4 > labels.boxes.length) {
    const grown = new Float32Array(labels.boxes.length * 2);
    grown.set(labels.boxes);
    labels.boxes = grown;
  }
  labels.boxes[at] = x0; labels.boxes[at + 1] = y0; labels.boxes[at + 2] = x1; labels.boxes[at + 3] = y1;
  labels.count++;
}
export function reserveLabelsEnd(): void { labels.version++; }

/** A nameplate's place in the stack; kept from frame to frame, so that a frame allocates nothing. */
interface Slot extends NameplateBox { lift: number; labelLift: number; top: number }

/** Every nameplate reports where it stands; the first of a frame stacks what the last frame reported. */
const plates = { frameTime: -1, slots: new Map<number, Slot>(), standing: [] as Slot[], count: 0 };

/** Report a nameplate's box (null: not drawn) and read how far to raise it. One frame stale, as the density tally is. */
export function tickNameplateStack(frameTime: number, id: number, box: Readonly<NameplateBox> | null): number {
  if (frameTime !== plates.frameTime) {
    plates.frameTime = frameTime;
    if (labels.seen !== labels.version) {
      labels.seen = labels.version;
      for (let i = 0; i < plates.count; i++) clearOfLabels(plates.standing[i]);
    }
    stack(plates.standing, plates.count, focusLabel);
    plates.count = 0;
  }
  let slot = plates.slots.get(id);
  if (!slot) {
    if (!box) return 0;
    slot = { id, x: 0, y: 0, width: 0, lift: 0, labelLift: 0, top: 0 };
    plates.slots.set(id, slot);
  }
  if (!box) { slot.lift = 0; slot.labelLift = 0; return 0; }
  slot.x = box.x; slot.y = box.y; slot.width = box.width;
  plates.standing[plates.count++] = slot;
  return slot.lift;
}

/** Forget a nameplate that is gone. */
export function releaseNameplate(id: number): void { plates.slots.delete(id); }

/** A name raised further than this no longer reads as its marker's: it stays, over the label. */
const LABEL_LIFT_MAX_PX = 3 * NAMEPLATE_LINE_PX;
/** Clear space a raised name asks for before it comes down again, so that it does not go up and down. */
const LABEL_SETTLE_PX = 4;

/** The top edge of the highest label a plate raised by `lift` would cover; Infinity when it is clear. */
function coveredTop(b: NameplateBox, lift: number, margin: number): number {
  const bottom = b.y - lift - NAMEPLATE_GAP_PX + margin, top = b.y - lift - NAMEPLATE_GAP_PX - NAMEPLATE_LINE_PX - margin;
  const left = b.x - b.width / 2 - margin, right = b.x + b.width / 2 + margin;
  let highest = Infinity;
  for (let i = 0; i < labels.count * 4; i += 4) {
    if (labels.boxes[i] < right && labels.boxes[i + 2] > left && labels.boxes[i + 1] < bottom && labels.boxes[i + 3] > top) {
      highest = Math.min(highest, labels.boxes[i + 1]);
    }
  }
  return highest;
}

/** Raise a plate over the labels it would cover. Decided when the labels are laid out, and held until the next time. */
function clearOfLabels(b: Slot): void {
  if (b.labelLift > 0 && coveredTop(b, 0, LABEL_SETTLE_PX) !== Infinity && coveredTop(b, b.labelLift, 0) === Infinity) return;
  let lift = 0;
  for (let top = coveredTop(b, 0, 0); top !== Infinity; top = coveredTop(b, lift, 0)) {
    // Half a pixel past it: rounding could otherwise leave the two touching, and this loop where it was.
    lift = b.y - NAMEPLATE_GAP_PX - top + 0.5;
    if (!(lift <= LABEL_LIFT_MAX_PX)) { lift = 0; break; }
  }
  b.labelLift = lift;
}

/**
 * How far to raise each nameplate so that no two cover each other, in CSS px.
 * From the overview, agents on neighbouring nodes share a few pixels. Lower ones
 * keep their place and the ones above move up, so a stack reads from its marker.
 * None covers `focus`, the selected node's block: an agent at work on it stands beside it.
 */
function stack(slots: Slot[], count: number, focus: FocusLabelBox | null): void {
  // Insertion sort in place, lowest on screen first: the order hardly changes from frame to frame.
  for (let i = 1; i < count; i++) {
    const s = slots[i];
    let j = i - 1;
    for (; j >= 0 && (slots[j].y < s.y || (slots[j].y === s.y && slots[j].id > s.id)); j--) slots[j + 1] = slots[j];
    slots[j + 1] = s;
  }
  for (let i = 0; i < count; i++) {
    const b = slots[i];
    let y = b.y - b.labelLift;
    if (focus && b.x + b.width / 2 > focus.left && b.x - b.width / 2 < focus.right
      && y - NAMEPLATE_GAP_PX > focus.top && y - NAMEPLATE_GAP_PX - NAMEPLATE_LINE_PX < focus.bottom) y = focus.top + NAMEPLATE_GAP_PX;
    // Each pass clears one nameplate for good, so as many passes as there are placed ones suffice.
    for (let moved = true; moved;) {
      moved = false;
      for (let k = 0; k < i; k++) {
        const o = slots[k];
        const above = o.top - NAMEPLATE_LINE_PX;
        // `above < y` as well: rounding may leave the two a hair under a line apart.
        if (Math.abs(o.x - b.x) < (o.width + b.width) / 2 && Math.abs(o.top - y) < NAMEPLATE_LINE_PX && above < y) { y = above; moved = true; }
      }
    }
    b.top = y;
    b.lift = b.y - y;
  }
}

/** The stack of a set of boxes, by id. */
export function stackNameplates(boxes: readonly NameplateBox[], focus: FocusLabelBox | null = null): Map<number, number> {
  const slots = boxes.map(b => ({ ...b, lift: 0, labelLift: 0, top: 0 }));
  stack(slots, slots.length, focus);
  return new Map(slots.map(s => [s.id, s.lift]));
}
