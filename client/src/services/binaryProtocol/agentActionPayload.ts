/**
 * The optional JSON payload of a 0x23 AGENT_ACTION event (ADR-2142, ADR-2135).
 *
 * One parser for every reader (transcript feed, registry, beam store). Producers send a JSON object
 * (`{intent, verification}` on action frames; `{intent, name, state}` on state frames) or a bare intent
 * string. A *state frame* is an event whose payload has a `state` key: presence plus lifecycle only, never
 * a beam, heat or drift credit. A `working` one may carry `quiet_s` (ADR-2266): the whole seconds since the agent's
 * last action, sent once that is a minute or more; or `blocked: true`, from an agent's word that it cannot go on
 * without its user until its next action. A server without these keys simply never says so.
 */
import type { AgentActionEvent } from './frameTypes';

export type AgentLifecycle = 'working' | 'done' | 'retired';

export interface ParsedActionPayload {
  intent?: string;
  verification?: string;
  name?: string;
  state?: AgentLifecycle;
  /** Seconds since the agent's last action, when the server says it has been quiet. */
  quietS?: number;
  /** The agent waits for its user. Only ever `true`. */
  blocked?: true;
}

/** The server names a quiet agent for half an hour at most: more than a day is a producer's mistake. */
const MAX_QUIET_S = 86_400;

const STATES: ReadonlySet<string> = new Set(['working', 'done', 'retired']);

/** Decode both payload shapes; anything undecodable yields `{}`. */
export function parseActionPayload(payload?: Uint8Array): ParsedActionPayload {
  if (!payload || payload.length === 0) return {};
  let text: string;
  try {
    text = new TextDecoder('utf-8', { fatal: false }).decode(payload).trim();
  } catch {
    return {};
  }
  if (!text) return {};

  if (text.startsWith('{')) {
    try {
      const obj = JSON.parse(text) as Record<string, unknown>;
      const str = (v: unknown) => (typeof v === 'string' ? v : undefined);
      const out: ParsedActionPayload = {
        intent: str(obj.intent) || undefined,
        verification: str(obj.verification) || undefined,
        name: str(obj.name) || undefined,
        state: typeof obj.state === 'string' && STATES.has(obj.state) ? (obj.state as AgentLifecycle) : undefined,
        quietS: typeof obj.quiet_s === 'number' && obj.quiet_s >= 0 && obj.quiet_s <= MAX_QUIET_S ? obj.quiet_s : undefined,
        blocked: obj.blocked === true ? true : undefined,
      };
      if (out.intent || out.verification || out.name || out.state) return out;
    } catch {
      // Not JSON after all: treat the whole string as intent.
    }
  }
  return { intent: text };
}

/** Whether the event is a state frame (its payload names a lifecycle `state`). */
export function isAgentStateFrame(event: Pick<AgentActionEvent, 'payload'>): boolean {
  const p = event.payload;
  if (!p || p.length === 0) return false;
  return parseActionPayload(p).state !== undefined;
}
