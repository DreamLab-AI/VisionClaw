/** How an agent is named, on its nameplate and everywhere else it is listed. */
import { demoRoleLabel } from './virtualAgents';
import type { BotsAgent } from './types/BotsTypes';

/** The roster record's name, else the registry name, else the demo role, else the wire id. */
export function nameplateText(
  wireId: number,
  registryName: string | undefined,
  record: Pick<BotsAgent, 'name'> | undefined,
): string {
  return record?.name || registryName || demoRoleLabel(wireId) || `agent 0x${(wireId >>> 0).toString(16)}`;
}
