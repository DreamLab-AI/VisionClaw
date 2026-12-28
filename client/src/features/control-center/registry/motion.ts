/**
 * Motion: how lively the layout is. One rule for the dock's dial and the headset's buttons, from the
 * server's table (`physics_fields::MOTION`; the headset's copy is `physics_fields.gd`): a move adds
 * that share of each number's range to what is stored. The one that sets the pace (the speed with
 * adaptive speed on, else the damping) stands for the dial's position.
 */
import { PHYSICS_PREFIX, physicsField } from './physicsSettings';
import { adaptiveSpeedOn } from './layoutModes';
import { makeDial } from './dial';
import doc from './physicsFields.json';

interface MotionPart { path: string; adaptive?: boolean; from: number; to: number }
const PARTS = doc.motion.parts as MotionPart[];

const dial = makeDial({
  mode: adaptiveSpeedOn,
  moves: () => true,
  parts: (get) => {
    const on = adaptiveSpeedOn(get);
    return PARTS.map((p) => {
      const v = get(PHYSICS_PREFIX + p.path);
      const stored = typeof v === 'number' && Number.isFinite(v) ? v : physicsField(p.path).default;
      const span = p.to - p.from;
      const lead = p.adaptive === on;
      return {
        path: PHYSICS_PREFIX + p.path,
        stored,
        low: Math.min(p.from, p.to),
        high: Math.max(p.from, p.to),
        stops: lead,
        place: lead ? (value: number) => (value - p.from) / span : undefined,
        moved: (by: number) => stored + by * span,
        turns: (value: number) => (value - stored) / span,
      };
    });
  },
});

export const { position: motionPosition, travel: motionTravel, writes: motionWrites, step: motionStep } = dial;
