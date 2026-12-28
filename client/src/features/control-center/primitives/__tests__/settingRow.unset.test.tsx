/** A stored setting without a value shows what acts meanwhile, and writes nothing by showing it. */
import React from 'react';
import { afterEach, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { SettingRow } from '../SettingRow';
import { ALL_FIELDS } from '../../registry/settingsRegistry';
import { applySettingWrites } from '../../state/settingWrites';
import { useSettingsStore } from '../../../../store/settingsStore';
import { autoSaveManager } from '../../../../store/autoSaveManager';
import { DEFAULT_EDGE_CEILING } from '../../../graph/utils/edgeCeiling';
import { agentTypeColour, generateAgentTypeColor } from '../../../bots/agentColours';

const PATH = 'visualisation.rendering.maxEdgesCeiling';
const row = ALL_FIELDS.find((f) => f.path === PATH)!;
const shown = () => Number(screen.getByTestId<HTMLInputElement>(`setting-${PATH}-readout`).value);
afterEach(cleanup);

it('Edge memory budget shows the renderer\'s own ceiling until one is stored', () => {
  render(<SettingRow field={row} groupId="look" />);
  expect(shown()).toBe(DEFAULT_EDGE_CEILING);
  expect(useSettingsStore.getState().get(PATH as never)).toBeUndefined();
  cleanup();
  applySettingWrites([{ path: PATH, value: 4096 }]);
  render(<SettingRow field={row} groupId="look" />);
  expect(shown()).toBe(4096);
});

it('a colour nobody set shows the colour drawn, or says that none is set', () => {
  const colourRow = (path: string) => {
    const { container } = render(<SettingRow field={ALL_FIELDS.find((f) => f.path === path)!} groupId="agents" />);
    return { swatch: screen.getByTestId<HTMLInputElement>(`setting-${path}`).value, readout: container.querySelector('.cc-value-readout')!.textContent };
  };
  const coder = 'visualisation.rendering.agentColors.coder';
  const others = 'visualisation.rendering.agentColors.default';
  const own = generateAgentTypeColor('coder');
  expect(colourRow(coder)).toEqual({ swatch: own.toLowerCase(), readout: own });
  expect(colourRow(others).readout).toBe('not set');
  expect(useSettingsStore.getState().get(others as never)).toBeUndefined();
  cleanup();
  applySettingWrites([{ path: others, value: '#040506' }]);
  expect(colourRow(others)).toEqual({ swatch: '#040506', readout: '#040506' });
  // every kind without its own is drawn in that one now, and its row says so; one with its own is not
  applySettingWrites([{ path: 'visualisation.rendering.agentColors.tester', value: '#070809' }]);
  const set = useSettingsStore.getState().settings.visualisation.rendering?.agentColors;
  const kinds = ALL_FIELDS.filter((f) => f.path?.startsWith('visualisation.rendering.agentColors.') && f.path !== others);
  expect(kinds).toHaveLength(10);
  for (const { path } of kinds) {
    cleanup();
    expect(colourRow(path!).readout, path).toBe(agentTypeColour(set)(path!.split('.').pop()!));
  }
  cleanup();
  expect(colourRow(coder).readout).toBe('#040506');
  cleanup();
  expect(colourRow('visualisation.rendering.agentColors.tester').readout).toBe('#070809');
});

it('one colour is put back to "not set", and only where one is set', () => {
  const coder = 'visualisation.rendering.agentColors.coder';
  const queen = 'visualisation.rendering.agentColors.queen';
  applySettingWrites([{ path: coder, value: '#010203' }, { path: queen, value: '#040506' }]);
  const field = ALL_FIELDS.find((f) => f.path === coder)!;
  render(<SettingRow field={field} groupId="agents" />);
  const queued = vi.spyOn(autoSaveManager, 'queueChange');
  fireEvent.click(screen.getByRole('button', { name: 'Clear Coder' }));
  expect(queued).toHaveBeenCalledWith(coder, undefined);
  expect(useSettingsStore.getState().get(coder as never)).toBeUndefined();
  expect(useSettingsStore.getState().get(queen as never)).toBe('#040506');
  expect(screen.queryByRole('button', { name: 'Clear Coder' })).toBeNull();
  queued.mockRestore();
});

it('a colour with a shipped value has no way to "not set"', () => {
  const path = 'visualisation.graphs.knowledge.labels.textColor';
  applySettingWrites([{ path, value: '#010203' }]);
  render(<SettingRow field={ALL_FIELDS.find((f) => f.path === path)!} groupId="labels" />);
  expect(screen.queryByRole('button', { name: /^Clear/ })).toBeNull();
});
