/** "Node size: ontology and agents" shows the size that acts and moves those nodes, whichever set is the largest. */
import React from 'react';
import { describe, it, expect, afterEach, beforeEach } from 'vitest';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { SettingRow } from '../SettingRow';
import { ALL_FIELDS } from '../../registry/settingsRegistry';
import { LARGEST_SET_SIZE_PATH, NODE_SIZE_PATH } from '../../registry/nodeSizePair';
import { applySettingWrites } from '../../state/settingWrites';
import { useSettingsStore } from '../../../../store/settingsStore';
import { publishLargestSet } from '../../../graph/state/largestSet';
import { nodeSizesOf, nodeWorldScale } from '../../../graph/utils/nodeScaling';
import type { GraphVisualMode } from '../../../graph/hooks/useGraphVisualState';

const LABEL = 'Node size: ontology and agents';
const row = ALL_FIELDS.find((f) => f.path === NODE_SIZE_PATH)!;
const stored = (path: string) => useSettingsStore.getState().get<number>(path as never);
const both = () => [stored(NODE_SIZE_PATH), stored(LARGEST_SET_SIZE_PATH)];
const box = () => screen.getByTestId<HTMLInputElement>(`setting-${NODE_SIZE_PATH}-readout`);
const type = (value: string) => { fireEvent.focus(box()); fireEvent.change(box(), { target: { value } }); fireEvent.blur(box()); };
const drawn = (mode: GraphVisualMode, largest: GraphVisualMode | null) => nodeWorldScale(
  { id: '1', label: 'n' } as never, new Map([['1', 4]]), mode, undefined, undefined,
  nodeSizesOf({ nodeSize: stored(NODE_SIZE_PATH), largestSetSize: stored(LARGEST_SET_SIZE_PATH) }, largest));

beforeEach(() => applySettingWrites([{ path: NODE_SIZE_PATH, value: 0.4 }, { path: LARGEST_SET_SIZE_PATH, value: 1 }]));
afterEach(() => { cleanup(); act(() => publishLargestSet(null)); });

describe(LABEL, () => {
  it('is one row, and the panel names no largest set', () => {
    expect(ALL_FIELDS.filter((f) => f.label.includes('ontology and agents') && f.label.startsWith('Node size'))).toHaveLength(1);
    expect(ALL_FIELDS.some((f) => f.path === LARGEST_SET_SIZE_PATH || /largest set/i.test(f.label))).toBe(false);
  });

  it.each([[null, 0.4], ['knowledge_graph', 0.4], ['ontology', 1], ['agent', 1]] as const)('shows what acts when the largest set is %s', (largest, shown) => {
    act(() => publishLargestSet(largest));
    render(<SettingRow field={row} groupId="look" />);
    expect(Number(box().value)).toBe(shown);
    expect(screen.getByText(LABEL)).toBeTruthy();
  });

  it('follows when the largest set changes, and writes nothing by it', () => {
    render(<SettingRow field={row} groupId="look" />);
    act(() => publishLargestSet('ontology'));
    expect(Number(box().value)).toBe(1);
    expect(both()).toEqual([0.4, 1]);
  });

  it.each([null, 'knowledge_graph', 'ontology', 'agent'] as const)('moves ontology and agents alike when the largest set is %s', (largest) => {
    act(() => publishLargestSet(largest));
    render(<SettingRow field={row} groupId="look" />);
    const before = (['ontology', 'agent', 'knowledge_graph'] as const).map((m) => drawn(m, largest));
    type(String(Number(box().value) * 2));
    const after = (['ontology', 'agent', 'knowledge_graph'] as const).map((m) => drawn(m, largest));
    expect(after[0]).toBeCloseTo(2 * before[0], 6);
    expect(after[1]).toBeCloseTo(2 * before[1], 6);
    expect(after[2]).toBe(before[2]);
    expect(both()).toEqual([0.8, 2]);
  });

  it('comes back to where it was', () => {
    for (const v of [0.7, 0.15, 0.95, 0.4]) applySettingWrites([{ path: NODE_SIZE_PATH, value: v }]);
    expect(stored(LARGEST_SET_SIZE_PATH)).toBeCloseTo(1, 6);
  });

  it('takes both numbers as they are when both are written', () => {
    applySettingWrites([{ path: NODE_SIZE_PATH, value: 0.5 }, { path: LARGEST_SET_SIZE_PATH, value: 2 }]);
    expect(both()).toEqual([0.5, 2]);
  });
});
