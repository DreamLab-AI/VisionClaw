/**
 * Server physics state for the status flyout, from GET /api/graph/settlement.
 *
 * This is the GPU actor's own settlement telemetry, shown next to the inferred
 * "Layout" readout (frame-throughput based, see useLayoutMotion). Both are kept: the
 * server number is the authority, the inferred one proves frames are really arriving.
 * Nothing is presented as a measurement unless the GPU actor answered
 * (`telemetryLive`), and "unreachable" is its own state rather than a guess.
 */

export interface PhysicsState {
  isSettled: boolean;
  stableFrameCount: number;
  kineticEnergy: number;
  /** false when the GPU actor did not answer: the numbers are run-state fallbacks. */
  telemetryLive: boolean;
  physicsRunning: boolean;
  /** The Physics switch is off. Undefined from a server that does not say. */
  switchedOff?: boolean;
  /** The server found no usable graphics card. A server from before this field says nothing: false. */
  engineMissing: boolean;
  /** The engine stopped after errors. Also false from an older server. */
  engineFailed: boolean;
}

export type PhysicsTone = 'moving' | 'settled' | 'paused' | 'unknown';

export interface PhysicsDescription {
  label: string;
  detail: string;
  tone: PhysicsTone;
}

const num = (v: unknown, fallback = 0): number => (typeof v === 'number' && Number.isFinite(v) ? v : fallback);

export function parsePhysicsState(raw: unknown): PhysicsState | null {
  const body = (raw as { data?: unknown } | null)?.data ?? raw;
  const b = body as { switchedOff?: unknown; settlementState?: Record<string, unknown>; telemetryLive?: unknown; physicsRunning?: unknown; engineMissing?: unknown; engineFailed?: unknown } | null;
  const s = b?.settlementState;
  if (!s || typeof s !== 'object') return null;
  return {
    isSettled: s.isSettled === true,
    stableFrameCount: num(s.stableFrameCount),
    kineticEnergy: num(s.kineticEnergy),
    telemetryLive: b?.telemetryLive === true,
    physicsRunning: b?.physicsRunning === true,
    switchedOff: typeof b?.switchedOff === 'boolean' ? b.switchedOff : undefined,
    engineMissing: b?.engineMissing === true,
    engineFailed: b?.engineFailed === true,
  };
}

export function describePhysicsState(p: PhysicsState | null): PhysicsDescription {
  if (!p) return { label: 'Unavailable', detail: 'physics state endpoint unreachable', tone: 'unknown' };
  if (!p.telemetryLive) {
    return { label: 'GPU not reporting', detail: 'no telemetry from the GPU actor', tone: 'unknown' };
  }
  if (p.engineMissing) {
    return { label: 'No graphics engine', detail: 'it did not start, so the layout stands still', tone: 'unknown' };
  }
  if (p.engineFailed) {
    return { label: 'Layout stopped', detail: 'the graphics engine had errors; changing a force tries again', tone: 'unknown' };
  }
  if (!p.physicsRunning && p.isSettled && p.switchedOff === false) {
    return { label: 'Settled', detail: 'at rest until a node, the graph or a force changes', tone: 'settled' };
  }
  if (!p.physicsRunning) return { label: 'Standing still', detail: 'no layout step is running', tone: 'paused' };
  if (p.isSettled) return { label: 'Settled', detail: `${p.stableFrameCount} stable frames`, tone: 'settled' };
  return { label: 'Settling', detail: `KE ${p.kineticEnergy.toFixed(2)}`, tone: 'moving' };
}
