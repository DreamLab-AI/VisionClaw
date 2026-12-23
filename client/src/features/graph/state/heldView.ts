/**
 * Camera and selection carried across a remount of the canvas. Both live inside it, so a lost
 * graphics device would otherwise also lose the user's place.
 */
interface View {
  camera: { position: number[]; target: number[] } | null;
  selectedNodeId: string | null;
}

let readCamera: (() => View['camera']) | null = null;
let selectedNodeId: string | null = null;
let held: View | null = null;

export function trackCamera(read: () => View['camera']): () => void {
  readCamera = read;
  return () => { if (readCamera === read) readCamera = null; };
}

export function trackSelection(id: string | null): void {
  selectedNodeId = id;
}

/**
 * Take the current view; the next canvas to mount starts from it. A canvas that never came up
 * has no camera to read, so a view still held from before it is kept.
 */
export function holdView(): void {
  held = { camera: readCamera?.() ?? held?.camera ?? null, selectedNodeId };
}

/** The new graph has mounted from the held view, or nobody will: later mounts start afresh. */
export function releaseView(): void {
  held = null;
}

export const heldCamera = () => held?.camera ?? null;
export const heldSelection = () => held?.selectedNodeId ?? null;
