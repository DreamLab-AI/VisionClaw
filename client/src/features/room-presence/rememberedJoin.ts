/** The name and room a person last joined with, for them alone: the next one at this browser starts empty. */
import { nostrAuth } from '../../services/nostrAuthService';

const NAME_KEY = 'visionclaw.room.name';
const ROOM_KEY = 'visionclaw.room.id';
const OWNER_KEY = 'visionclaw.room.of';

const me = (): string => nostrAuth.getCurrentUser()?.pubkey ?? '';

export function rememberedJoin(): { name: string; room: string } {
  try {
    // A sign-in can end without a sign-out (a closed browser), so whose they are is kept with them.
    if (localStorage.getItem(OWNER_KEY) !== me()) return { name: '', room: '' };
    return { name: localStorage.getItem(NAME_KEY) ?? '', room: localStorage.getItem(ROOM_KEY) ?? '' };
  } catch { return { name: '', room: '' }; }
}

export function rememberJoin(name: string, room: string | null): void {
  try {
    if (localStorage.getItem(OWNER_KEY) !== me()) forgetJoin();
    localStorage.setItem(OWNER_KEY, me());
    localStorage.setItem(NAME_KEY, name);
    if (room !== null) localStorage.setItem(ROOM_KEY, room);
  } catch { /* it is only a convenience */ }
}

export function forgetJoin(): void {
  try { [NAME_KEY, ROOM_KEY, OWNER_KEY].forEach((key) => localStorage.removeItem(key)); } catch { /* as above */ }
}
