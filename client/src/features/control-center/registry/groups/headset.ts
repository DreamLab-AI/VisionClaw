/**
 * Source group: Headset. Settings only the headset obeys, stored for everybody under
 * `visualisation.headset` (the `visual` bucket). Range, step, default and words come from
 * `headsetFields.json`, which the Rust definition (`headset_config::FIELDS`) emits and the
 * headset's own panel loads too; nothing is typed in here.
 */
import type { GroupData, RegistryField } from '../types';
import fieldsDoc from '../headsetFields.json';

export const HEADSET_PREFIX = 'visualisation.headset.';

const fields: RegistryField[] = fieldsDoc.fields.map((row) => ({
  key: `headset.${row.key}`,
  subgroup: 'Room',
  label: row.label,
  type: 'slider' as const,
  min: row.min,
  max: row.max,
  step: row.step,
  path: `${HEADSET_PREFIX}${row.key}`,
  description: row.description,
}));

export const headset: GroupData = {
  id: 'headset',
  label: 'Headset',
  description: 'What the graph is like for somebody who stands in it with a headset.',
  loadPaths: ['visualisation.headset'],
  fields,
};
