/** The nameplate in the frame loop: where it stands, when it keeps its name, how it is raised. */
import React, { useRef, useEffect } from 'react';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, act, cleanup } from '@testing-library/react';
import * as THREE from 'three';

const scene = vi.hoisted(() => ({ frames: new Set<{ current: (s: unknown) => void }>(), camera: null as unknown as THREE.PerspectiveCamera }));
vi.mock('@react-three/fiber', () => ({
  useThree: (select: (s: unknown) => unknown) => select({ camera: scene.camera }),
  useFrame: (cb: (s: unknown) => void) => {
    const ref = useRef(cb);
    ref.current = cb;
    useEffect(() => { scene.frames.add(ref); return () => { scene.frames.delete(ref); }; }, []);
  },
}));
vi.mock('@react-three/drei', () => ({ Html: ({ children }: { children: React.ReactNode }) => <>{children}</> }));
vi.mock('../../../graph/utils/overlayHost', () => ({ useOverlayPortal: () => undefined }));
vi.mock('../../agentMarkerPass', () => ({ agentMarkerPosition: (_: unknown, out: THREE.Vector3) => { out.set(0, 0, 0); return true; } }));

import { AgentNameplate, NAMEPLATE_NAME_MAX_PX } from '../AgentNameplate';
import { useNamelessAgents } from '../../namedAgents';
import { useAgentTargetStore } from '../../../../store/agentTargetStore';
import { AGENT_MARKER_RADIUS, agentMarkerRadius, worldPerPxAtUnit } from '../../virtualAgents';

let time = 5000;
const size = { width: 1000, height: 800 };
function frame(): void {
  time += 1;
  act(() => { for (const f of scene.frames) f.current({ clock: { elapsedTime: time }, size }); });
}

describe('AgentNameplate in the frame loop, far from the camera', () => {
  beforeEach(() => {
    scene.camera = new THREE.PerspectiveCamera(75, 1.25, 0.1, 1e5);
    scene.camera.position.set(0, 0, 1000);
    scene.camera.updateMatrixWorld();
    useAgentTargetStore.getState().clear();
    useAgentTargetStore.setState({ seenAt: new Map([[1, 1], [2, 1]]) });
    Object.defineProperty(HTMLElement.prototype, 'offsetWidth', { configurable: true, get: () => 60 });
  });
  afterEach(() => { cleanup(); delete (HTMLElement.prototype as unknown as { offsetWidth?: number }).offsetWidth; });

  function mount() {
    const view = render(<><AgentNameplate wireId={1} color="#fff" /><AgentNameplate wireId={2} color="#fff" /></>);
    const groups = [...view.container.querySelectorAll('group')] as unknown as { position: THREE.Vector3 }[];
    for (const g of groups) g.position = new THREE.Vector3();
    return { view, groups };
  }

  it('keeps both names, stands them on the marker as drawn and raises one over the other', () => {
    const { view, groups } = mount();
    frame(); frame(); frame();
    const plates = [...view.container.querySelectorAll<HTMLElement>('[data-testid=agent-nameplate]')];
    expect(plates).toHaveLength(2);
    const drawn = agentMarkerRadius(1000, worldPerPxAtUnit(75, size.height));
    expect(drawn).toBeGreaterThan(AGENT_MARKER_RADIUS);
    expect(groups[0].position.y).toBeCloseTo(drawn, 5);
    expect(plates.map((p) => p.style.transform).sort()).toEqual(['', 'translateY(-18px)']);
  });

  const names = (c: HTMLElement) => [...c.querySelectorAll<HTMLElement>('[data-testid=agent-nameplate]')].map((p) => p.textContent);

  it('marks a demo agent and no other', () => {
    const { container } = render(<><AgentNameplate wireId={0x8000d001} color="#fff" /><AgentNameplate wireId={0x82000005} color="#fff" /></>);
    expect(names(container)).toEqual(['Architectdemo', 'agent 0x82000005']);
  });

  it('cuts a long name at a width of its own, and leaves the rest of the plate whole', () => {
    const name = 'x'.repeat(200);
    useAgentTargetStore.setState({ agents: new Map([[0x8000d001, { state: 'working', name, quietS: 720 }]]) });
    const { container } = render(<AgentNameplate wireId={0x8000d001} color="#fff" />);
    const span = [...container.querySelectorAll('span')].find((e) => e.textContent === name)!;
    expect(span.style.maxWidth).toBe(`${NAMEPLATE_NAME_MAX_PX}px`);
    expect(span.style.textOverflow).toBe('ellipsis');
    expect(names(container)[0]).toBe(`${name}demo· no word for 12 min`);
  });

  it('says on the plate that an agent is blocked', () => {
    useAgentTargetStore.setState({ agents: new Map([[0x82000005, { state: 'working', name: 'Scout', blocked: true }]]) });
    const { container } = render(<AgentNameplate wireId={0x82000005} color="#fff" />);
    expect(names(container)).toEqual(['Scout· blocked']);
  });

  it('drops the name of an agent that has no place, and says how many have none', () => {
    const view = render(<><AgentNameplate wireId={1} color="#fff" /><AgentNameplate wireId={2} color="#fff" named={false} /></>);
    for (const g of [...view.container.querySelectorAll('group')] as unknown as { position: THREE.Vector3 }[]) g.position = new THREE.Vector3();
    frame(); frame();
    expect(names(view.container)).toEqual(['agent 0x1']);
    expect([...useNamelessAgents.getState().ids]).toEqual([2]);
    view.unmount();
    expect(useNamelessAgents.getState().ids.size).toBe(0);
  });

  it('reads no layout in a frame', () => {
    let reads = 0;
    Object.defineProperty(HTMLElement.prototype, 'offsetWidth', { configurable: true, get: () => { reads++; return 60; } });
    mount();
    frame();
    const settled = reads;
    for (let i = 0; i < 10; i++) frame();
    expect(settled).toBeGreaterThan(0);
    expect(reads).toBe(settled);
  });
});
