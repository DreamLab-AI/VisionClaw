/** A marker far from the camera is drawn no smaller than its least size on screen. */
import React, { useEffect, useRef } from 'react';
import { describe, it, expect, vi, afterEach } from 'vitest';
import { render, act, cleanup } from '@testing-library/react';
import * as THREE from 'three';

const frames = vi.hoisted(() => new Set<{ current: (s: unknown) => void }>());
vi.mock('@react-three/fiber', () => ({
  useFrame: (cb: (s: unknown) => void) => {
    const ref = useRef(cb);
    ref.current = cb;
    useEffect(() => { frames.add(ref); return () => { frames.delete(ref); }; }, []);
  },
}));

import { VirtualAgentMarkers } from '../VirtualAgentMarkers';
import { agentMarkers } from '../../../bots/agentMarkerPass';
import { agentMarkerRadius, worldPerPxAtUnit } from '../../../bots/virtualAgents';

afterEach(() => { cleanup(); agentMarkers.positions.clear(); vi.restoreAllMocks(); });

describe('agent marker size', () => {
  it('scales a distant marker up to its least size on screen', () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    // Under react-dom the tag is a DOM element: give every element the mesh's buffers for the ref and the frame.
    const mesh = new THREE.InstancedMesh(new THREE.SphereGeometry(1), new THREE.MeshBasicMaterial(), 64);
    const proto = HTMLElement.prototype as unknown as Record<string, unknown>;
    Object.assign(proto, { setMatrixAt: mesh.setMatrixAt.bind(mesh), setColorAt: () => {}, instanceMatrix: mesh.instanceMatrix, instanceColor: new THREE.InstancedBufferAttribute(new Float32Array(192), 3) });
    render(<VirtualAgentMarkers />);
    agentMarkers.positions.set(0x82000001, { x: 0, y: 0, z: 0 } as never);
    const camera = new THREE.PerspectiveCamera(75, 1.25, 0.1, 1e5);
    camera.position.set(0, 0, 1000);
    act(() => { for (const f of frames) f.current({ camera, size: { width: 1000, height: 800 } }); });
    const m = new THREE.Matrix4();
    mesh.getMatrixAt(0, m);
    for (const k of ['setMatrixAt', 'setColorAt', 'instanceMatrix', 'instanceColor']) delete proto[k];
    expect(m.elements[0]).toBeCloseTo(agentMarkerRadius(1000, worldPerPxAtUnit(75, 800)), 4);
  });
});
