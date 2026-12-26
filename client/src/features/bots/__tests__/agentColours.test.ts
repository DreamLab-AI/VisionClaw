/** Which colour a kind of agent is drawn in, and that its row in the settings shows that one. */
import { expect, it } from 'vitest';
import { agentTypeColour, generateAgentTypeColor } from '../agentColours';
import { ALL_FIELDS } from '../../control-center/registry/settingsRegistry';

const KINDS = 'visualisation.rendering.agentColors.';

it('the colour set for the kind, else the one for all others, else its own', () => {
  const set = { coder: '#010203', default: '#040506' };
  expect(agentTypeColour(set)('coder')).toBe('#010203');
  expect(agentTypeColour(set)('tester')).toBe('#040506');
  expect(agentTypeColour(set)('somebody-new')).toBe('#040506');
  expect(agentTypeColour({ coder: '#010203' })('tester')).toBe(generateAgentTypeColor('tester'));
  expect(agentTypeColour(undefined)('coder')).toBe(generateAgentTypeColor('coder'));
});

it('while none is set, each row shows what its kind is drawn in', () => {
  const rows = ALL_FIELDS.filter((f) => f.path?.startsWith(KINDS));
  expect(rows).toHaveLength(11);
  for (const row of rows) {
    const kind = row.path!.slice(KINDS.length);
    // "Default / Other" has no one colour: every kind keeps its own
    expect(row.default, kind).toBe(kind === 'default' ? undefined : agentTypeColour(undefined)(kind));
  }
});
