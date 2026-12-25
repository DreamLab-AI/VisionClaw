import type * as THREE from 'three';
import { createLogger } from '../../utils/loggerConfig';

const logger = createLogger('nodeGlow');

/** Material properties three's node renderer reads beyond the typed ones. */
export interface TSLNodeProperties {
  emissiveNode: unknown;
  opacityNode: unknown;
  positionNode: unknown;
  needsUpdate: boolean;
}

/**
 * Page and ontology nodes shine in their own colour, so the colour scheme and the
 * community colours stay readable (ADR-2273). How strongly is the material's
 * `emissiveIntensity`, which GemNodes sets from the panel each frame: a material with
 * an emissiveNode has to read it itself, three does not apply it. Nothing else changes
 * the brightness or the opacity from node to node, since a colour scale is read by its
 * lightness.
 *
 * @returns false if the nodes could not be built; the plain material then stays.
 */
export async function applyOwnColourGlow(material: THREE.MeshStandardMaterial): Promise<boolean> {
  try {
    const { float, mix, diffuseColor, dot, materialReference, normalize, normalView, oneMinus, positionView, pow, saturate } =
      // eslint-disable-next-line @typescript-eslint/no-explicit-any -- three's TSL exports have no stable public types
      await import('three/tsl') as any;
    const rim = pow(oneMinus(saturate(dot(normalView, normalize(positionView.negate())))), float(3.0));
    const augmented = material as unknown as TSLNodeProperties;
    augmented.emissiveNode = diffuseColor.rgb.mul(materialReference('emissiveIntensity', 'float', material));
    augmented.opacityNode = mix(float(material.opacity), float(0.95), rim);
    augmented.needsUpdate = true;
    return true;
  } catch (err) {
    logger.warn('the glow could not be built; the plain material stays', err);
    return false;
  }
}
