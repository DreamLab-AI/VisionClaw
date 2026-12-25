/** Two hierarchy shapes at once are said and can be ended by a button; nothing ends them unasked. */
import React from 'react';
import { describe, it, expect, afterEach, beforeEach, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';
import { hierarchyConflict } from '../../registry/hierarchyShapes';
import { LAYOUT_MODE_PATH, PHYSICS_PREFIX as P, physicsField } from '../../registry/physicsSettings';
import { ALL_FIELDS, REGISTRY } from '../../registry/settingsRegistry';
import { applySettingWrites } from '../../state/settingWrites';
import { HierarchyNotice } from '../HierarchyNotice';
import { SettingRow } from '../SettingRow';
import { useSettingsStore } from '@/store/settingsStore';

vi.mock('@/api/layoutApi', () => ({ layoutApi: { setMode: vi.fn().mockResolvedValue({}) } }));

const NONE = { layoutMode: 'forceDirected', dagBiasK: 0, layerBiasK: 0, 'semantic.dag.enabled': false, 'semantic.dag.levelAttraction': 0.03 };
const doc = (over: Record<string, unknown>) => (path: string) => ({ ...NONE, ...over } as Record<string, unknown>)[path.slice(P.length)];
const put = (over: Record<string, unknown>) =>
  act(() => applySettingWrites(Object.entries({ ...NONE, ...over }).map(([k, value]) => ({ path: P + k, value }))));
const stored = (key: string) =>
  (P + key).split('.').reduce<unknown>((o, k) => (o as Record<string, unknown>)[k], useSettingsStore.getState().settings);

beforeEach(() => put({}));
afterEach(cleanup);

describe('hierarchy shapes', () => {
  it('one shape, or none, is no conflict', () => {
    for (const over of [{}, { dagBiasK: 0.6 }, { layerBiasK: 1 }, { 'semantic.dag.enabled': true }, { layoutMode: 'radial' }]) {
      expect(hierarchyConflict(doc(over)), JSON.stringify(over)).toBeNull();
    }
    expect(hierarchyConflict(doc({ dagBiasK: 0.6, 'semantic.dag.enabled': true, 'semantic.dag.levelAttraction': 0 }))).toBeNull();
  });

  it('a shape the layout mode asks for counts, and is not offered to be turned off', () => {
    const c = hierarchyConflict(doc({ layoutMode: 'radial', layerBiasK: 1 }))!;
    expect(c.on.map((s) => s.id)).toEqual(['spheres', 'floors']);
    expect(c.keep.map((k) => k.shape.id)).toEqual(['spheres']);
  });

  it('is said in the panel; a button keeps one, and only then something changes', () => {
    render(<HierarchyNotice />);
    expect(screen.queryByTestId('hierarchy-conflict')).toBeNull();
    put({ dagBiasK: 0.6, layerBiasK: 1, 'semantic.dag.enabled': true });
    expect(screen.getByTestId('hierarchy-conflict').textContent).toMatch(/^Spheres, floors and levels are on/);
    expect([stored('dagBiasK'), stored('layerBiasK'), stored('semantic.dag.enabled')]).toEqual([0.6, 1, true]);
    fireEvent.click(screen.getByTestId('hierarchy-keep-floors'));
    expect([stored('dagBiasK'), stored('layerBiasK'), stored('semantic.dag.enabled')]).toEqual([0, 1, false]);
    expect(screen.queryByTestId('hierarchy-conflict')).toBeNull();
  });

  it('all three stand under Hierarchy', () => {
    const under = REGISTRY.find((g) => g.id === 'layout')!.fields.filter((f) => f.subgroup === 'Hierarchy').map((f) => f.path!.slice(P.length));
    expect(under).toEqual(expect.arrayContaining(['dagBiasK', 'dagLevelDistance', 'layerBiasK', 'layerSpacing', 'semantic.dag.enabled']));
  });
});

describe('a distance acts only with its shape', () => {
  const row = (key: string) => <SettingRow field={ALL_FIELDS.find((f) => f.path === P + key)!} groupId="layout" />;
  const idle = (key: string) => screen.queryByTestId(`inactive-setting-${P}${key}`)?.textContent ?? null;

  it('says which switch makes it act, and is idle while that is off', () => {
    render(<>{['dagLevelDistance', 'layerSpacing', 'semantic.dag.verticalSpacing'].map((k) => <React.Fragment key={k}>{row(k)}</React.Fragment>)}</>);
    expect(idle('dagLevelDistance')).toBe('Idle while "Spheres: pull" is 0');
    expect(idle('layerSpacing')).toBe('Idle while "Floors: pull" is 0');
    expect(idle('semantic.dag.verticalSpacing')).toBe('Idle while "Levels" is off');
    expect(document.querySelectorAll('.cc-row[data-idle]')).toHaveLength(3);
    // The layout mode's own pull counts as well.
    put({ layoutMode: 'radial' });
    expect([idle('dagLevelDistance'), idle('layerSpacing') !== null]).toEqual([null, true]);
    put({ dagBiasK: 0.6, layerBiasK: 1, 'semantic.dag.enabled': true });
    expect(document.querySelectorAll('.cc-row[data-idle]')).toHaveLength(0);
  });

  it('the three are told apart by their first word', () => {
    const label = (key: string) => ALL_FIELDS.find((f) => f.path === P + key)!.label;
    expect([label('dagLevelDistance'), label('layerSpacing'), label('semantic.dag.verticalSpacing')]).toEqual([
      'Spheres: distance between spheres', 'Floors: height between floors', 'Levels: height between levels',
    ]);
  });
});

describe('a stored 0 that the layout mode fills', () => {
  const field = ALL_FIELDS.find((f) => f.path === `${P}dagBiasK`)!;
  const note = () => screen.queryByTestId(`acting-setting-${field.path}`)?.textContent ?? null;

  it('shows the number that acts, and stays 0', () => {
    render(<SettingRow field={field} groupId="layout" />);
    expect(note()).toBeNull();
    put({ [LAYOUT_MODE_PATH.slice(P.length)]: 'radial' });
    expect(note()).toContain(`${physicsField('dagBiasK').zeroIs!.radial} acts`);
    expect(stored('dagBiasK')).toBe(0);
    put({ layoutMode: 'radial', dagBiasK: 0.4 });
    expect(note()).toBeNull();
  });
});
