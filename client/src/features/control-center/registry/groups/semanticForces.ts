/**
 * Semantic-force controls, built from `semanticFields.json`: the single description of the
 * `physics.semantic` group, emitted by the Rust definition (`semantic_config::FIELDS`) and
 * pinned to it by a Rust test. Labels, ranges and steps are therefore not maintained here; the
 * XR HUD loads the same document. Every value is stored by the ordinary physics PUT and applied
 * by the GPU exactly as stored: there is no scale or multiplier in between.
 */
import type { RegistryField } from '../types';
import fieldsDoc from '../semanticFields.json';

interface SemanticFieldRow {
  path: string;
  group: string;
  label: string;
  description: string;
  /** `stored`: kept in the document, read by nothing, so not shown */
  kind: 'slider' | 'toggle' | 'stored';
  /** the switch that must be on for this row to act */
  actsWhile?: string;
  default: number | boolean;
  min?: number;
  max?: number;
  step?: number;
}

const P = 'visualisation.graphs.knowledge.physics.semantic.';

export const SEMANTIC_FIELD_ROWS = (fieldsDoc as { fields: SemanticFieldRow[] }).fields;

export const semanticFields: RegistryField[] = SEMANTIC_FIELD_ROWS.filter((row) => row.kind !== 'stored').map((row) => {
  const base = {
    key: `semantic.${row.path}`,
    subgroup: `Semantic: ${row.group}`,
    label: row.label,
    path: `${P}${row.path}`,
    description: row.description,
    ...(row.actsWhile
      ? {
          actsWhen: {
            path: `${P}${row.actsWhile}`,
            equals: true,
            shipped: SEMANTIC_FIELD_ROWS.find((r) => r.path === row.actsWhile)!.default === true,
            otherwise: `Idle while "${SEMANTIC_FIELD_ROWS.find((r) => r.path === row.actsWhile)!.label}" is off`,
          },
        }
      : {}),
  };
  return row.kind === 'toggle'
    ? { ...base, type: 'toggle' as const }
    : { ...base, type: 'slider' as const, min: row.min, max: row.max, step: row.step };
});
