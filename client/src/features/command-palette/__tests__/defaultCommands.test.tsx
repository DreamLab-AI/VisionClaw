/** Each default palette command does something observable, and each badge names a bound key. */
import React from 'react';
import { describe, it, expect, beforeAll, beforeEach, afterEach, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';

vi.mock('../../../api/settingsApi', () => ({
  settingsApi: {
    getSettingsByPaths: vi.fn(async () => ({})),
    updateSettingsByPaths: vi.fn(async () => ({})),
    getAllSettings: vi.fn(async () => ({})),
  },
}));

import { ControlCenter } from '../../control-center/ControlCenter';
import { useControlCenterUI } from '../../control-center/state/useControlCenterUI';
import { useSettingsStore } from '../../../store/settingsStore';
import { commandRegistry } from '../CommandRegistry';
import { registerDefaultCategories, registerDefaultCommands } from '../defaultCommands';

const run = (id: string) => act(async () => { await commandRegistry.getCommand(id)!.handler(); });
const reload = vi.fn();
const realLocation = window.location;

/** One observable effect per command. A new command needs an entry here. */
const EFFECTS: Record<string, () => Promise<void>> = {
  'nav.settings': async () => {
    await run('nav.settings');
    expect(useControlCenterUI.getState().openPanel).toBe(true);
    expect(screen.getByTestId('settings-panel')).toBeInTheDocument();
  },
  'nav.help': async () => {
    await run('nav.help');
    expect(await screen.findByTestId('shortcut-sheet')).toBeInTheDocument();
  },
  'help.keyboard': async () => {
    await run('help.keyboard');
    expect(await screen.findByTestId('shortcut-sheet')).toBeInTheDocument();
  },
  'settings.reset': async () => {
    vi.spyOn(window, 'confirm').mockReturnValue(true);
    const reset = vi.spyOn(useSettingsStore.getState(), 'resetSettings').mockResolvedValue(undefined);
    await run('settings.reset');
    expect(reset).toHaveBeenCalled();
    expect(reload).toHaveBeenCalled();
  },
  'settings.export': async () => {
    vi.spyOn(useSettingsStore.getState(), 'exportSettings').mockResolvedValue('{}');
    URL.createObjectURL = vi.fn(() => 'blob:x');
    URL.revokeObjectURL = vi.fn();
    const click = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
    await run('settings.export');
    expect(click).toHaveBeenCalled();
  },
  'settings.import': async () => {
    const click = vi.spyOn(HTMLInputElement.prototype, 'click').mockImplementation(() => {});
    await run('settings.import');
    expect(click).toHaveBeenCalled();
  },
  'view.fullscreen': async () => {
    document.documentElement.requestFullscreen = vi.fn(async () => {});
    await run('view.fullscreen');
    expect(document.documentElement.requestFullscreen).toHaveBeenCalled();
  },
  'system.reload': async () => {
    await run('system.reload');
    expect(reload).toHaveBeenCalled();
  },
  'system.save': async () => {
    const flush = vi.spyOn(useSettingsStore.getState(), 'flushPendingUpdates').mockResolvedValue(undefined);
    await run('system.save');
    expect(flush).toHaveBeenCalled();
  },
};

beforeAll(() => {
  registerDefaultCategories();
  registerDefaultCommands();
});

beforeEach(() => {
  reload.mockReset();
  Object.defineProperty(window, 'location', { configurable: true, value: { ...realLocation, reload } });
  vi.spyOn(useSettingsStore.getState(), 'ensureLoaded').mockResolvedValue(undefined);
  useControlCenterUI.setState({ openPanel: false, activeGroup: null, shortcutSheetOpen: false, drawerTab: null });
  render(<ControlCenter showStats={false} enableBloom={false} />);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  Object.defineProperty(window, 'location', { configurable: true, value: realLocation });
});

describe('default palette commands', () => {
  it('every one is covered below', () => {
    expect(commandRegistry.getAllCommands().map((c) => c.id).sort()).toEqual(Object.keys(EFFECTS).sort());
  });

  it.each(Object.keys(EFFECTS))('%s has an observable effect', (id) => EFFECTS[id]());

  it('the only badge is "?", and that key works', async () => {
    const badged = commandRegistry.getAllCommands().filter((c) => c.shortcut);
    expect(badged.map((c) => c.shortcut!.key)).toEqual(['?']);
    act(() => { fireEvent.keyDown(window, { key: '?', shiftKey: true }); });
    expect(await screen.findByTestId('shortcut-sheet')).toBeInTheDocument();
  });
});
