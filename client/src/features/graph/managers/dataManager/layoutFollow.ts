import { createLogger, createErrorMetadata } from '../../../../utils/loggerConfig';
import type { Node } from '../graphWorkerProxy';
import type { FetchedGraph, Settlement } from './restClient';

const logger = createLogger('GraphDataManager.layoutFollow');

/**
 * Waits between the answers of one load. A recorded 9,909-node layout took about 750 physics steps
 * (13 seconds at 60 a second) to gather into one body; the later looks are for slower cards and
 * larger graphs. Each look reads every node's position, which is why there are few.
 */
export const FOLLOW_DELAYS_MS = [5_000, 15_000, 40_000, 100_000];

/** Fired on `window` when nodes have been moved to a later snapshot. */
export const LAYOUT_PLACED_EVENT = 'visionclaw:layout-placed';

/** Mean movement between two answers, as a share of the mean distance from the centre, that counts as still. */
const STILL_SHARE = 0.02;

interface FollowDeps {
  /** True while the position stream is up: it then owns the positions. */
  streamLive: () => boolean;
  /** False when asking would open the signer's prompt, which nobody asked for. */
  mayAsk: () => boolean;
  ask: () => Promise<FetchedGraph>;
  place: (nodes: Node[]) => Promise<void>;
}

/** Without physics telemetry the server may also say "settled", with nothing measured. */
const measured = (s: Settlement | undefined): s is Settlement =>
  s !== undefined && (s.stableFrameCount > 0 || s.kineticEnergy > 0);

function allButStill(before: Node[], after: Node[]): boolean {
  const old = new Map(before.map((n) => [n.id, n.position]));
  const centre = { x: 0, y: 0, z: 0 };
  for (const { position: p } of after) { centre.x += p.x; centre.y += p.y; centre.z += p.z; }
  let moved = 0, spread = 0;
  for (const { id, position: p } of after) {
    const q = old.get(id);
    if (!q) continue;
    moved += Math.hypot(p.x - q.x, p.y - q.y, p.z - q.z);
    spread += Math.hypot(p.x - centre.x / after.length, p.y - centre.y / after.length, p.z - centre.z / after.length);
  }
  // A running layout always moves a little: no movement at all is a stalled server, not a still graph.
  return moved > 0 && moved <= STILL_SHARE * spread;
}

/**
 * Follows the layout over REST for a client without the position stream, such as a signed-out
 * visitor of a public-read server (ADR-2251). Without it the first snapshot, however early, is the
 * only one that visitor ever sees.
 */
export class LayoutFollow {
  private timer: ReturnType<typeof setTimeout> | null = null;
  /** Changes on every start and stop, so an answer to an earlier run is dropped. */
  private run = 0;
  /** Stops waiting for the tab to be shown or the network to return. */
  private unwait: (() => void) | null = null;
  /** The look still to come, kept across a pause. */
  private due: { step: number; last: FetchedGraph } | null = null;

  constructor(private readonly deps: FollowDeps) {}

  start(first: FetchedGraph): void {
    this.stop();
    if (first.nodes.length > 0) this.next(this.run, 0, first);
  }

  stop(): void {
    this.pause();
    this.due = null;
  }

  /** Stop looking while another load is under way; `resume` if it brings nothing. */
  pause(): void {
    this.run++;
    if (this.timer !== null) clearTimeout(this.timer);
    this.timer = null;
    this.unwait?.();
  }

  resume(): void {
    if (this.due && this.timer === null && !this.unwait) this.next(this.run, this.due.step, this.due.last);
  }

  /** Look when `event` next says it is worth it; the look is not used up meanwhile. */
  private lookOn(target: Document | Window, event: string, run: number, step: number, last: FetchedGraph): void {
    const wake = () => {
      if (document.hidden) return;
      this.unwait?.();
      void this.look(run, step, last);
    };
    this.unwait = () => {
      target.removeEventListener(event, wake);
      this.unwait = null;
    };
    target.addEventListener(event, wake);
  }

  private next(run: number, step: number, last: FetchedGraph): void {
    this.timer = null;
    this.due = null;
    if (step >= FOLLOW_DELAYS_MS.length || (measured(last.settlement) && last.settlement.isSettled)) return;
    this.due = { step, last };
    this.timer = setTimeout(() => { void this.look(run, step, last); }, FOLLOW_DELAYS_MS[step]);
  }

  private async look(run: number, step: number, last: FetchedGraph): Promise<void> {
    if (this.deps.streamLive() || !this.deps.mayAsk()) { this.due = null; return; }
    // Nobody sees a hidden tab's picture.
    if (document.hidden) { this.lookOn(document, 'visibilitychange', run, step, last); return; }
    let latest = last;
    try {
      const answer = await this.deps.ask();
      // An answer older than the stream's own positions must not undo them.
      if (run !== this.run) return;
      if (this.deps.streamLive()) { this.due = null; return; }
      await this.deps.place(answer.nodes);
      if (run !== this.run) return;
      if (measured(answer.settlement) && allButStill(last.nodes, answer.nodes)) { this.due = null; return; }
      latest = answer;
    } catch (error) {
      logger.warn('Asking for the layout again failed:', createErrorMetadata(error));
      if (run !== this.run) return;
      // Refused: the answer to the next ask would be the same.
      const status = (error as { status?: number }).status;
      if (status === 401 || status === 403) { this.due = null; return; }
      // Wait out a lost network. `onLine` is only trusted after a failure: Chrome can report
      // offline on a machine that reaches its server.
      if (status === undefined && navigator.onLine === false) {
        this.lookOn(window, 'online', run, step, last);
        return;
      }
    }
    this.next(run, step + 1, latest);
  }
}
