/**
 * The path being shown, drawn over the graph at a constant width on screen.
 *
 * The highlight tubes have a width in the world, so from the distance at which a whole
 * path fits the view they are thinner than a pixel. Positions are read every frame, so
 * the line follows the layout, and it crosses nodes the filters hide. It is drawn under
 * the labels (renderOrder 10).
 */
import React, { useRef } from 'react';
import { useFrame } from '@react-three/fiber';
import * as THREE from 'three';

/** Line width as a share of the view height: about 3 px on a 1000 px view. */
const WIDTH = 0.003;
const UP = new THREE.Vector3(0, 1, 0);
const a = new THREE.Vector3(), b = new THREE.Vector3(), dir = new THREE.Vector3();

/** Lay a unit cylinder from `from` to `to`; hidden when either end has no position. */
export function placeSegment(
  mesh: THREE.Object3D, positions: Float32Array, from: number | undefined, to: number | undefined, camera: THREE.Camera,
): void {
  mesh.visible = from !== undefined && to !== undefined && Math.max(from, to) * 3 + 2 < positions.length;
  if (!mesh.visible) return;
  a.fromArray(positions, from! * 3);
  b.fromArray(positions, to! * 3);
  const length = dir.subVectors(b, a).length();
  if (length < 1e-4) { mesh.visible = false; return; }
  mesh.quaternion.setFromUnitVectors(UP, dir.divideScalar(length));
  mesh.position.addVectors(a, b).multiplyScalar(0.5);
  const fov = (camera as THREE.PerspectiveCamera).fov ?? 50;
  const viewHeight = 2 * camera.position.distanceTo(mesh.position) * Math.tan(THREE.MathUtils.degToRad(fov / 2));
  const radius = (viewHeight * WIDTH) / 2;
  mesh.scale.set(radius, length, radius);
}

export const PathLine: React.FC<{
  ids: readonly string[];
  nodeIdToIndexMap: ReadonlyMap<string, number>;
  nodePositionsRef: React.RefObject<Float32Array | null>;
  color: string;
}> = ({ ids, nodeIdToIndexMap, nodePositionsRef, color }) => {
  const group = useRef<THREE.Group>(null);
  useFrame(({ camera }) => {
    const positions = nodePositionsRef.current;
    if (!positions) return;
    group.current?.children.forEach((m, i) =>
      placeSegment(m, positions, nodeIdToIndexMap.get(ids[i]), nodeIdToIndexMap.get(ids[i + 1]), camera));
  });
  return (
    <group ref={group} name="path-line">
      {ids.slice(1).map((id) => (
        <mesh key={id} visible={false} frustumCulled={false} renderOrder={9} raycast={() => null}>
          <cylinderGeometry args={[1, 1, 1, 8, 1, true]} />
          <meshBasicMaterial color={color} transparent opacity={0.9} depthTest={false} depthWrite={false} toneMapped={false} />
        </mesh>
      ))}
    </group>
  );
};
