/**
 * AgentNameplate.tsx — the label above an agent's marker (ADR-2142 / ADR-2135).
 *
 * The anchor is the marker map's position and nothing else (`nameplateAnchor`), raised by the
 * marker's own radius so that the label stands clear of the sphere however near the camera is. The text is the
 * `/bots/data` record's name when the roster knows the agent, else the name the agent's state frame carried
 * (the registry), else its wire id. Level of detail by camera distance (`nameplateTier`); a `named` agent
 * (`namedAgents`) keeps its name at any distance. Names are stacked so that none covers another, and cut at
 * `NAMEPLATE_NAME_MAX_PX`: the list and the card have them in full.
 */
import React, { useCallback, useEffect, useRef, useState } from 'react';
import { useFrame, useThree } from '@react-three/fiber';
import { Html } from '@react-three/drei';
import * as THREE from 'three';
import { useAgentTargetStore } from '../../../store/agentTargetStore';
import { useSettingsStore } from '../../../store/settingsStore';
import { agentMarkerPosition } from '../agentMarkerPass';
import { nameplateText } from '../agentNames';
import { agentState, agentStateText, isWaitingState, stateColour } from '../agentState';
import { agentMarkerRadius, isVirtualAgentId, worldPerPxAtUnit } from '../virtualAgents';
import { reportNameless } from '../namedAgents';
import { observeResize } from '../../control-center/primitives/observeResize';
import { DemoBadge } from './DemoBadge';
import type { BotsAgent } from '../types/BotsTypes';
import {
  computeNameplateTier, tickNameplateDensity, tickNameplateStack, releaseNameplate, NAMEPLATE_DENSITY_LIMIT, NAMEPLATE_GAP_PX, NAMEPLATE_HYSTERESIS,
  NAMEPLATE_NAME_DISTANCE_FACTOR, type NameplateTier,
} from '../nameplateTier';
import { useOverlayPortal } from '../../graph/utils/overlayHost';

export { nameplateText };

/** Where a nameplate sits: the agent's marker position, from the marker map. */
export function nameplateAnchor(wireId: number | string, out: { set(x: number, y: number, z: number): unknown }): boolean {
  return agentMarkerPosition(wireId, out);
}

export interface AgentNameplateProps {
  wireId: number;
  record?: BotsAgent;
  color: string;
  /** Keep the name at any distance. */
  named?: boolean;
}

export const NAMEPLATE_NAME_MAX_PX = 160;

const _p = new THREE.Vector3();
const _up = new THREE.Vector3();
const _screen = new THREE.Vector3();

export const AgentNameplate: React.FC<AgentNameplateProps> = ({ wireId, record, color, named = true }) => {
  const overlayPortal = useOverlayPortal();
  const ref = useRef<THREE.Group>(null);
  const camera = useThree(s => s.camera);
  const registryName = useAgentTargetStore(s => s.agents.get(wireId)?.name);
  const state = useAgentTargetStore(s => agentState(s.agents.get(wireId), record));
  const waits = isWaitingState(state);
  const stateText = useAgentTargetStore(s => agentStateText(s.agents.get(wireId), record));
  const agentVisuals = useSettingsStore(s => s.settings?.visualisation?.graphTypeVisuals?.agent);
  const lod = agentVisuals?.nameplateLod ?? true;
  const fullDistance = agentVisuals?.nameplateFullDistance ?? 40;
  const [tier, setTier] = useState<NameplateTier>('full');
  const tierRef = useRef<NameplateTier>('full');
  const plateRef = useRef<HTMLDivElement | null>(null);
  const boxRef = useRef({ id: wireId, x: 0, y: 0, width: 0 });
  const liftRef = useRef(0);
  const unobserve = useRef<(() => void) | null>(null);
  // The width is read when the plate changes size, never in a frame: that would force a layout each time.
  const attachPlate = useCallback((el: HTMLDivElement | null) => {
    unobserve.current?.();
    unobserve.current = null;
    plateRef.current = el;
    liftRef.current = 0;
    if (!el) return;
    const measure = () => { boxRef.current.width = el.offsetWidth; };
    measure();
    unobserve.current = observeResize(el, measure);
  }, []);
  useEffect(() => () => { releaseNameplate(wireId); reportNameless(wireId, false); }, [wireId]);

  useFrame((state) => {
    const g = ref.current;
    if (!g) return;
    const ok = nameplateAnchor(wireId, _p);
    g.visible = ok;
    if (!ok) { reportNameless(wireId, false); tickNameplateStack(state.clock.elapsedTime, wireId, null); return; }
    const dist = camera.position.distanceTo(_p);
    const drawn = agentMarkerRadius(dist, worldPerPxAtUnit((camera as THREE.PerspectiveCamera).fov, state.size.height));
    g.position.copy(_p).addScaledVector(_up.set(0, 1, 0).applyQuaternion(camera.quaternion), drawn);
    let next: NameplateTier = 'full';
    if (lod) {
      const crowd = tickNameplateDensity(state.clock.elapsedTime, dist < fullDistance);
      next = computeNameplateTier(dist, tierRef.current, {
        fullDistance,
        nameDistance: fullDistance * NAMEPLATE_NAME_DISTANCE_FACTOR,
        hysteresis: NAMEPLATE_HYSTERESIS,
        capName: crowd > NAMEPLATE_DENSITY_LIMIT,
        keepName: named,
      });
    }
    if (next !== tierRef.current) { tierRef.current = next; setTier(next); }
    reportNameless(wireId, next === 'hidden');
    const plate = plateRef.current;
    _screen.copy(g.position).project(camera);
    const stands = next === 'name' && plate !== null && _screen.z < 1;
    const box = boxRef.current;
    box.id = wireId;
    box.x = (_screen.x + 1) * 0.5 * state.size.width;
    box.y = (1 - _screen.y) * 0.5 * state.size.height;
    const lift = tickNameplateStack(state.clock.elapsedTime, wireId, stands ? box : null);
    if (plate && lift !== liftRef.current) {
      liftRef.current = lift;
      plate.style.transform = lift > 0 ? `translateY(${-lift}px)` : '';
    }
  });

  const text = nameplateText(wireId, registryName, record);
  return (
    <group ref={ref} visible={false}>
      {tier !== 'hidden' && (
        // drei's `center` is itself a transform, which this one would replace: centre here.
        <Html portal={overlayPortal} style={{ pointerEvents: 'none', whiteSpace: 'nowrap', textAlign: 'center', transform: `translate(-50%, calc(-100% - ${NAMEPLATE_GAP_PX}px))` }}>
          <div ref={attachPlate} data-testid="agent-nameplate" style={{ color: '#fff', fontSize: '11px', lineHeight: '14px', padding: '1px 6px', borderRadius: '4px', borderStyle: 'solid', borderColor: waits ? stateColour(state) : color, borderWidth: '1px 1px 1px 4px', background: 'rgba(0, 0, 20, 0.92)' }}>
            {/* On the name's own line: the stack reserves one line per plate. */}
            <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'center', gap: '4px', height: '14px' }}>
              <span style={{ maxWidth: NAMEPLATE_NAME_MAX_PX, overflow: 'hidden', textOverflow: 'ellipsis' }}>{text}</span>
              {isVirtualAgentId(wireId) && <DemoBadge />}
              {waits && <span>· {stateText}</span>}
            </div>
            {tier === 'full' && record && <div style={{ fontSize: '9px', opacity: 0.8 }}>{waits ? record.type : `${record.type} · ${stateText}`}</div>}
          </div>
        </Html>
      )}
    </group>
  );
};

export default AgentNameplate;
