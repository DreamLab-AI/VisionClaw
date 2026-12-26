/** A stored setting without a value shows what acts meanwhile, and writes nothing by showing it. */
import React from 'react';
import { afterEach, expect, it } from 'vitest';
import { cleanup, render, screen } from '@testing-library/react';
import { SettingRow } from '../SettingRow';
import { ALL_FIELDS } from '../../registry/settingsRegistry';
import { applySettingWrites } from '../../state/settingWrites';
import { useSettingsStore } from '../../../../store/settingsStore';
import { DEFAULT_EDGE_CEILING } from '../../../graph/utils/edgeCeiling';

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
