/**
 * Which layout values act in the current mode (kernel: visionclaw_unified.cu).
 *
 * Two flags decide it. LinLog mode takes repulsion from scalingRatio and reads
 * neither repelK, restLength nor ssspAlpha; springK then acts only on the edges of
 * a node being dragged. Adaptive speed sets each velocity from globalSpeed and
 * ignores damping; without it, damping acts and globalSpeed does not.
 */
export type SettingGetter = (path: string) => unknown;

const P = 'visualisation.graphs.knowledge.physics.';

export const LIN_LOG_PATH = `${P}linLogMode`;
export const ADAPTIVE_SPEED_PATH = `${P}adaptiveSpeed`;

/** Both flags ship on, so a value that has not loaded yet counts as on. */
export const linLogOn = (get: SettingGetter): boolean => get(LIN_LOG_PATH) !== false;
export const adaptiveSpeedOn = (get: SettingGetter): boolean => get(ADAPTIVE_SPEED_PATH) !== false;
