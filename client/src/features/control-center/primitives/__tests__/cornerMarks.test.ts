/** Escape finds a corner panel by `data-corner-item`: whoever uses useCornerPanel has to carry the mark. */
import { expect, it } from 'vitest';

const sources = import.meta.glob<string>('/src/features/**/*.tsx', { query: '?raw', import: 'default', eager: true });

it('every surface with a corner panel carries the id of its panel', () => {
  const users = Object.entries(sources).filter(([path, text]) => !path.includes('__tests__') && /= useCornerPanel\(/.test(text));
  expect(users.map(([path]) => path.split('/').pop()).sort()).toEqual([
    'AcspCaseQueue.tsx', 'AgentOpsSurface.tsx', 'CandidatePanel.tsx', 'HeadsetSignerPairing.tsx', 'KpiPanel.tsx', 'RoomStrip.tsx', 'StatusSurface.tsx',
  ]);
  for (const [path, text] of users) expect(text, path).toContain('data-corner-item={cornerId}');
});
