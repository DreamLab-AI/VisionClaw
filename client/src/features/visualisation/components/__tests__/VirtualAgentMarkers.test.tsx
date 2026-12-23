// The marker mesh mounts before any agent exists. three compiles its shader on the first draw, without
// instance colours if the mesh has none yet, and never looks again: every marker is then white.
import React from 'react';
import { describe, it, expect, vi } from 'vitest';
import * as THREE from 'three';

vi.mock('@react-three/fiber', () => ({ useFrame: () => {} }));

import { withInstanceColour } from '../VirtualAgentMarkers';

describe('agent marker colours', () => {
  it('has an instance colour for every slot before the first draw', () => {
    const mesh = new THREE.InstancedMesh(new THREE.SphereGeometry(1), new THREE.MeshBasicMaterial(), 64);
    expect(mesh.instanceColor).toBeNull();
    withInstanceColour(mesh);
    expect(mesh.instanceColor?.count).toBe(64);
    const held = mesh.instanceColor;
    withInstanceColour(mesh);
    expect(mesh.instanceColor).toBe(held);
  });
});
