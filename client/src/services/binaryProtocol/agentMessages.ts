import { createLogger } from '../../utils/loggerConfig';
import { AGENT_ACTION_HEADER_SIZE } from './frameTypes';
import type { AgentActionEvent, AgentActionType } from './frameTypes';

const logger = createLogger('BinaryWebSocketProtocol');

export function decodeAgentAction(payload: ArrayBuffer): AgentActionEvent | null {
  if (payload.byteLength < AGENT_ACTION_HEADER_SIZE) {
    logger.error('Agent action payload too small');
    return null;
  }

  const view = new DataView(payload);

  const sourceAgentId = view.getUint32(0, true);
  const targetNodeId = view.getUint32(4, true);
  const actionType = view.getUint8(8) as AgentActionType;
  const timestamp = view.getUint32(9, true);
  const durationMs = view.getUint16(13, true);

  const event: AgentActionEvent = {
    sourceAgentId,
    targetNodeId,
    actionType,
    timestamp,
    durationMs,
  };

  // Extract optional payload
  if (payload.byteLength > AGENT_ACTION_HEADER_SIZE) {
    event.payload = new Uint8Array(payload.slice(AGENT_ACTION_HEADER_SIZE));
  }

  return event;
}

export function decodeAgentActions(payload: ArrayBuffer): AgentActionEvent[] {
  const events: AgentActionEvent[] = [];

  if (payload.byteLength < 2) {
    logger.error('Agent actions batch payload too small');
    return events;
  }

  const view = new DataView(payload);
  const eventCount = view.getUint16(0, true);
  let offset = 2;

  for (let i = 0; i < eventCount; i++) {
    if (offset + 2 > payload.byteLength) {
      logger.warn('Truncated event length in agent actions batch');
      break;
    }

    const eventLen = view.getUint16(offset, true);
    offset += 2;

    if (offset + eventLen > payload.byteLength) {
      logger.warn('Truncated event data in agent actions batch');
      break;
    }

    const eventPayload = payload.slice(offset, offset + eventLen);
    const event = decodeAgentAction(eventPayload);
    if (event) {
      events.push(event);
    }
    offset += eventLen;
  }

  return events;
}
