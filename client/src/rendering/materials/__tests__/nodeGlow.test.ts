import { describe, expect, it } from 'vitest';
import * as THREE from 'three';
import { applyOwnColourGlow, type TSLNodeProperties } from '../nodeGlow';
import { createGemNodeMaterial } from '../GemNodeMaterial';
import { createCrystalOrbMaterial } from '../CrystalOrbMaterial';

/** Every node a TSL expression is made of. */
function parts(root: unknown): Record<string, unknown>[] {
  const seen = new Set<unknown>();
  const walk = (n: unknown) => {
    if (!n || typeof n !== 'object' || seen.has(n)) return;
    seen.add(n);
    (n as { getChildren?: () => Iterable<unknown> }).getChildren && [...(n as { getChildren: () => Iterable<unknown> }).getChildren()].forEach(walk);
  };
  walk(root);
  return [...seen] as Record<string, unknown>[];
}

describe.each([
  ['page', createGemNodeMaterial],
  ['ontology', createCrystalOrbMaterial],
])('the glow of a %s node', (_name, create) => {
  const make = async () => {
    const material = create().material as THREE.MeshStandardMaterial;
    expect(await applyOwnColourGlow(material)).toBe(true);
    return { material, nodes: material as unknown as TSLNodeProperties };
  };

  it('is the colour of the node times what the panel sets, and nothing else', async () => {
    const { material, nodes } = await make();
    const glow = parts(nodes.emissiveNode);
    expect(glow.some((n) => n.name === 'DiffuseColor')).toBe(true);
    const intensity = glow.filter((n) => n.property === 'emissiveIntensity');
    expect(intensity).toHaveLength(1);
    expect(intensity[0].material).toBe(material);
    // A fixed colour or a second factor would be a constant.
    expect(glow.filter((n) => (n.constructor as { type?: string }).type === 'ConstNode')).toHaveLength(0);
  });

  it('is more solid at the rim than in the middle, and by nothing per node', async () => {
    const { material, nodes } = await make();
    const opacity = parts(nodes.opacityNode);
    const constants = opacity.filter((n) => (n.constructor as { type?: string }).type === 'ConstNode').map((n) => n.value);
    expect(constants).toContain(material.opacity);
    expect(constants).toContain(0.95);
    expect(opacity.some((n) => n.name === 'normalView')).toBe(true);
    expect(opacity.some((n) => (n.constructor as { type?: string }).type === 'InstanceIndexNode' || n.scope === 'instance')).toBe(false);
  });

  it('lies on a material that adds no colour of its own', async () => {
    const { material } = await make();
    expect(material.color.getHex()).toBe(0xffffff);
    expect(material.emissive.getHex()).toBe(0);
  });
});
