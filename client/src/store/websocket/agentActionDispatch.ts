/**
 * Hands the 0x23 frames to everything that shows agents.
 *
 * An action names its page by number. While the graph held here may not be the server's
 * (graphDoubt.ts) that number can stand under another page's label, so what an action says is held
 * back until the graph is in. That the agent is there, and in what state, is passed on at once.
 */
import type { AgentActionEvent } from '../../services/binaryProtocol/frameTypes';
import { isAgentStateFrame, parseActionPayload } from '../../services/binaryProtocol/agentActionPayload';
import { agentWireId } from '../../features/bots/virtualAgents';
import { AGENT_ACTIVITY_LIMIT, useAgentActivityStore } from '../../features/bots/agentActivityStore';
import { useAgentTargetStore } from '../agentTargetStore';
import { pushTransientBeams } from '../transientBeamStore';
import { emit } from './connectionManager';
import { graphInDoubt, useGraphDoubt } from './graphDoubt';

/** A beam shows an action as it happens: one held longer than this is not shown late. */
const BEAM_FRESH_MS = 3000;

let heldWork: Array<{ action: AgentActionEvent; at: number }> = [];
/** The last page number each agent named while in doubt; keep-alives name one too. */
const heldTargets = new Map<number, number>();

export function dropHeldActions(): void {
  heldWork = [];
  heldTargets.clear();
}

function show(work: AgentActionEvent[], at: number): void {
  // Live transcript + attention heat consume this event.
  emit('agent-action', work);
  // Embodied transient beams (TransientBeamsLayer): a distinct sink, so neither path starves the other.
  if (Date.now() - at < BEAM_FRESH_MS) pushTransientBeams(work);
  // The Agent Ops activity list, kept whether or not the panel is open.
  useAgentActivityStore.getState().push(work, at);
}

function hold(actions: AgentActionEvent[], work: AgentActionEvent[]): void {
  const at = Date.now();
  heldWork = heldWork.concat(work.map((action) => ({ action, at }))).slice(-AGENT_ACTIVITY_LIMIT);
  for (const a of actions) {
    const id = agentWireId(a.sourceAgentId);
    if (parseActionPayload(a.payload).state === 'retired') heldTargets.delete(id);
    else if (a.targetNodeId > 0) heldTargets.set(id, a.targetNodeId);
  }
}

function release(): void {
  const work = heldWork;
  const targets = new Map(heldTargets);
  dropHeldActions();
  for (let i = 0; i < work.length;) {
    const { at } = work[i];
    const batch: AgentActionEvent[] = [];
    while (i < work.length && work[i].at === at) batch.push(work[i++].action);
    show(batch, at);
  }
  useAgentTargetStore.getState().setTargets(targets);
}

useGraphDoubt.subscribe((now, before) => {
  // Held under the numbers of a graph that has changed again since.
  if (now.raised !== before.raised) dropHeldActions();
  else if (before.inDoubt && !now.inDoubt) release();
});

export function dispatchAgentActions(actions: AgentActionEvent[]): void {
  if (actions.length === 0) return;
  // State frames (ADR-2142 / ADR-2135) are presence plus lifecycle only: they reach the registry and
  // nothing else, so the 5 s keep-alive adds no beam, heat, drift credit or transcript line.
  const work = actions.some(isAgentStateFrame) ? actions.filter((a) => !isAgentStateFrame(a)) : actions;
  const { pushActions } = useAgentTargetStore.getState();
  if (graphInDoubt()) {
    hold(actions, work);
    pushActions(actions.map((a) => ({ ...a, targetNodeId: 0 })));
    return;
  }
  if (work.length > 0) show(work, Date.now());
  // The agent registry: every source id with live evidence, and its lifecycle (agentTargetStore).
  pushActions(actions);
}
