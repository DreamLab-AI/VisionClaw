import { useEffect, useRef } from 'react';
import { useThree } from '@react-three/fiber';
import type { Vector3 } from 'three';
import { heldCamera, trackCamera } from '../state/heldView';

/** Inside the canvas: lets heldView read the camera, and puts back one it holds. */
export function KeepView(): null {
  const camera = useThree((s) => s.camera);
  const controls = useThree((s) => s.controls) as { target: Vector3; update: () => void } | null;
  const invalidate = useThree((s) => s.invalidate);
  // Read while mounting: the graph, which mounts with or after this, then releases the held view.
  const view = useRef(heldCamera());

  useEffect(() => {
    // Without the controls there is no target, and they would undo a camera set before them.
    if (!controls) return;
    const held = view.current;
    view.current = null;
    if (held) {
      camera.position.fromArray(held.position);
      controls.target.fromArray(held.target);
      controls.update();
      invalidate();
    }
    return trackCamera(() => ({ position: camera.position.toArray(), target: controls.target.toArray() }));
  }, [camera, controls, invalidate]);

  return null;
}
