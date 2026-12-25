/** What can be said after an order to start or stop an agent, and who may give one. */
import { useOwnRole } from '../../services/powerUserStatus';
import { useSettingsStore } from '../../store/settingsStore';

/**
 * Whether it is certain that the order had no effect. The server refused it, or says so in `word`. A timeout,
 * a lost connection or any other failure says nothing: the order may have been carried out before.
 */
export function certainlyNot(error: unknown, word: 'started' | 'stopped'): boolean {
  const { status = 0, data } = (error ?? {}) as { status?: number; data?: Record<string, unknown> | null };
  return (status >= 400 && status < 500 && status !== 408) || data?.[word] === false;
}

export const statusOf = (error: unknown): number | undefined => (error as { status?: number } | null)?.status;

/** Known to be a viewer, whose orders the server refuses. Its 403 stays the rule for everybody else. */
export function useIsViewer(): boolean {
  const user = useSettingsStore((s) => s.user);
  const own = useOwnRole();
  return !!user && !user.isPowerUser && own?.pubkey === user.pubkey.toLowerCase() && own.role === 'viewer';
}

export const STARTING_TAKES_EDITOR = 'Starting an agent takes the Editor role.';
export const STOPPING_TAKES_EDITOR = 'Stopping an agent takes the Editor role.';
