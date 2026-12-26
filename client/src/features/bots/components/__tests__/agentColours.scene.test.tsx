/** A colour set for a kind of agent reaches its marker, its name and its trail. */
import React, { useEffect, useRef } from 'react';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { act, cleanup, render } from '@testing-library/react';
import * as THREE from 'three';

const frames = vi.hoisted(() => new Set<{ current: (s: unknown) => void }>());
const drawn = vi.hoisted(() => ({ name: '', trail: '' }));
const ID = 0x82000001;
vi.mock('@react-three/fiber', () => ({
  useFrame: (cb: (s: unknown) => void) => {
    const ref = useRef(cb);
    ref.current = cb;
    useEffect(() => { frames.add(ref); return () => { frames.delete(ref); }; }, []);
  },
}));
vi.mock('../../contexts/BotsDataContext', () => {
  const value = { botsData: { agents: [{ id: 'a', type: 'coder', wireId: 0x82000001 }], edges: [] } };
  return { useBotsDataOptional: () => value };
});
vi.mock('../../namedAgents', () => ({ useNamedAgents: () => new Set() }));
vi.mock('../AgentNameplate', () => ({ AgentNameplate: ({ color }: { color: string }) => { drawn.name = color; return null; } }));
vi.mock('../AgentTrail', () => ({ TRAIL_DEFAULT_LENGTH: 24, AgentTrail: ({ color }: { color: string }) => { drawn.trail = color; return null; } }));
vi.mock('../AgentCollabEdges', () => ({ AgentCollabEdges: () => null }));
vi.mock('../../chain/ChainPaymentLabels', () => ({ ChainPaymentLabels: () => null }));

import { AgentOverlay } from '../AgentOverlay';
import { VirtualAgentMarkers } from '../../../visualisation/components/VirtualAgentMarkers';
import { agentMarkers } from '../../agentMarkerPass';
import { useAgentTargetStore } from '../../../../store/agentTargetStore';
import { applySettingWrites } from '../../../control-center/state/settingWrites';

const SET = '#010203';
beforeEach(() => {
  applySettingWrites([{ path: 'visualisation.rendering.agentColors.coder', value: SET }]);
  useAgentTargetStore.setState({ seenAt: new Map([[ID, 1]]), agents: new Map([[ID, { state: 'working' }]]) });
});
afterEach(() => { cleanup(); agentMarkers.positions.clear(); useAgentTargetStore.getState().clear(); vi.restoreAllMocks(); });

it('its name and its trail', () => {
  render(<AgentOverlay />);
  expect(drawn).toEqual({ name: SET, trail: SET });
});

it('its marker', () => {
  vi.spyOn(console, 'error').mockImplementation(() => {});
  // Under react-dom the tag is a DOM element: give every element the mesh's buffers for the ref and the frame.
  const mesh = new THREE.InstancedMesh(new THREE.SphereGeometry(1), new THREE.MeshBasicMaterial(), 64);
  const colours: string[] = [];
  const proto = HTMLElement.prototype as unknown as Record<string, unknown>;
  Object.assign(proto, { setMatrixAt: () => {}, setColorAt: (_: number, c: THREE.Color) => colours.push(`#${c.getHexString()}`), instanceMatrix: mesh.instanceMatrix, instanceColor: new THREE.InstancedBufferAttribute(new Float32Array(192), 3) });
  render(<VirtualAgentMarkers />);
  agentMarkers.positions.set(ID, { x: 0, y: 0, z: 0 } as never);
  act(() => { for (const f of frames) f.current({ camera: new THREE.PerspectiveCamera(), size: { width: 1000, height: 800 } }); });
  for (const k of ['setMatrixAt', 'setColorAt', 'instanceMatrix', 'instanceColor']) delete proto[k];
  expect(colours).toEqual([SET]);
});
