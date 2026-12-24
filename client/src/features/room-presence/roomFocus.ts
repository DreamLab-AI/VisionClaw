/** Asks the canvas to take the camera to a person or to the node they point at. */
import type { Position } from './roomStore';

export const ROOM_FOCUS_EVENT = 'visionclaw:room-focus';

export type RoomFocus = { node: number } | { position: Position };

export function focusInRoom(detail: RoomFocus): void {
  window.dispatchEvent(new CustomEvent<RoomFocus>(ROOM_FOCUS_EVENT, { detail }));
}
