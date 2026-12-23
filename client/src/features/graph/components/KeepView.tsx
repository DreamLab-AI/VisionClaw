import { useEffect, useRef } from 'react';
import { useThree } from '@react-three/fiber';
import type { Vector3 } from 'three';
import { heldCamera, trackCamera } from '../state/heldView';

/** Inside the canvas: lets heldView read the camera, and puts back one it holds. */
export function KeepView(): null {
  const camera = useThree((s) => s.camera);
  const controls = useThree((s) => s.controls) as { target: Vector3; update: () => void } | null;
  const invalidate = useThree((s) => s.invalidate);
  const restored = useRef(false);

  useEffect(() => {
    // Without the controls there is no target, and they would undo a camera set before them.
    if (!controls) return;
    const view = heldCamera();
    if (view && !restored.current) {
      restored.current = true;
      camera.position.fromArray(view.position);
      controls.target.fromArray(view.target);
      controls.update();
      invalidate();
    }
    return trackCamera(() => ({ position: camera.position.toArray(), target: controls.target.toArray() }));
  }, [camera, controls, invalidate]);

  return null;
}
