import * as THREE from 'three';

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

export interface CrystalOrbMaterialResult {
  material: THREE.Material;
  uniforms: {
    time: { value: number };
    glowStrength: { value: number };
    pulseSpeed: { value: number };
  };
  ready: Promise<void>;
}

// ---------------------------------------------------------------------------
// Shared crystal orb material.
// ---------------------------------------------------------------------------

export function createCrystalOrbMaterial(): CrystalOrbMaterialResult {
  const uniforms = { time: { value: 0 }, glowStrength: { value: 1.2 }, pulseSpeed: { value: 0.8 } };

  const material = new THREE.MeshStandardMaterial({
    // White, so that the colour of each instance is drawn as it is (ADR-2273).
    color: new THREE.Color(1, 1, 1),
    // Translucent but cheap: FrontSide + depthWrite:true bounds the overdraw that
    // 52k double-sided orbs caused, while transparent:true reactivates the Fresnel
    // opacityNode (applyOwnColourGlow) for the glassy orb look.
    roughness: 0.12,
    metalness: 0.0,
    transparent: true,
    opacity: 0.85,
    side: THREE.FrontSide,
    depthWrite: true,
    emissive: new THREE.Color(0, 0, 0),
    // envMapIntensity scales reflected-environment light (GraphCanvas installs
    // scene.environment, a drei PMREM).
    envMapIntensity: 2.0,
  });

  const ready = Promise.resolve();

  return { material, uniforms, ready };
}

export function createCrystalOrbGeometry(): THREE.IcosahedronGeometry {
  // Faceted icosahedron (detail=1, 80 tris) instead of a smooth 16×16 sphere
  // (~480 tris). Nodes render a few px wide in dense graphs, so smoothness was
  // invisible cost; at 50k+ instances this is the dominant triangle budget
  // (~27M → ~4M). The flat facets read as crystalline, not lo-fi, at node scale.
  return new THREE.IcosahedronGeometry(0.5, 1);
}
