import { StateCreator } from 'zustand'
import { createLogger, createErrorMetadata } from '../../utils/loggerConfig'
import { settingsApi } from '../../api/settingsApi'
import { useSettingsSyncStatus } from '../settingsSyncStatus'
import { autoSaveManager } from '../autoSaveManager'
import { currentWriter, inOrder, limited } from '../settingsWriteOrder'
import { serverBucketForPath } from '../../api/settings/schemaMappings'

/** Record a direct write's outcome (setByPath / batchUpdate bypass the auto-save queue). */
function recordWrite(paths: string[], ok: boolean, writer: number): void {
  if (writer !== currentWriter()) return // the next person's settings know nothing of it
  const server = paths.filter((p) => serverBucketForPath(p) !== null)
  if (server.length === 0) return
  const status = useSettingsSyncStatus.getState()
  if (ok) status.markSaved(server)
  else status.markUnsaved(server, 'failed')
}
import { SettingsState, SettingsPath } from './settingsTypes'
import {
  getAllAvailableSettingsPaths,
  getAllSettingsPaths,
  setNestedValue,
} from './settingsHelpers'

const logger = createLogger('SettingsStore')

export type PersistenceSlice = Pick<
  SettingsState,
  | 'getByPath'
  | 'setByPath'
  | 'batchUpdate'
  | 'flushPendingUpdates'
  | 'resetSettings'
  | 'exportSettings'
  | 'importSettings'
>

export const createPersistenceSlice: StateCreator<SettingsState, [], [], PersistenceSlice> = (set, get) => ({
  getByPath: async <T>(path: SettingsPath): Promise<T> => {
    try {
      const value = await settingsApi.getSettingByPath(path);
      return value as T;
    } catch (error) {
      logger.error(`Failed to get setting by path ${path}:`, createErrorMetadata(error));
      const localValue = get().get<T>(path);
      return localValue as T;
    }
  },

  setByPath: <T>(path: SettingsPath, value: T) => {
    const state = get();
    const writer = currentWriter();

    // Update Zustand state without triggering server sync from set()
    state.set(path, value, true);

    // Single server write from setByPath
    autoSaveManager.supersede(new Map([[path as string, value as unknown]]));
    inOrder(() => limited(settingsApi.updateSettingByPath(path, value))).then(() => recordWrite([path], true, writer)).catch(error => {
      recordWrite([path], false, writer)
      logger.error(`Failed to update setting ${path}:`, createErrorMetadata(error));
    });
  },

  batchUpdate: (updates: Array<{path: SettingsPath, value: unknown}>) => {
    // Accumulate all changes locally without triggering per-key server writes
    set(state => {
      const newPartialSettings = { ...state.partialSettings };
      const newLoadedPaths = new Set(state.loadedPaths);
      for (const { path, value } of updates) {
        setNestedValue(newPartialSettings as Record<string, unknown>, path, value);
        newLoadedPaths.add(path);
      }
      return {
        partialSettings: newPartialSettings,
        settings: newPartialSettings,
        loadedPaths: newLoadedPaths
      };
    });

    // Single batched server write
    const paths = updates.map(u => u.path as string)
    const writer = currentWriter()
    autoSaveManager.supersede(new Map(updates.map(u => [u.path as string, u.value])));
    return inOrder(() => limited(settingsApi.updateSettingsByPaths(updates.map(u => ({ path: u.path, value: u.value }))))).then(() => {
      recordWrite(paths, true, writer)
      return true
    }, error => {
      recordWrite(paths, false, writer)
      logger.error('Failed to batch update settings:', createErrorMetadata(error));
      return false
    });
  },

  flushPendingUpdates: async (): Promise<void> => {
    await settingsApi.flushPendingUpdates();
  },

  resetSettings: async (): Promise<void> => {
    try {
      // In the same turn, so nothing chosen before can follow the reset; if it fails, all is kept.
      await inOrder(async () => {
        await limited(settingsApi.resetSettings());
        autoSaveManager.discardAll();
      });

      set({
        partialSettings: {},
        settings: {},
        loadedPaths: new Set()
      });

      await get().initialize();

      logger.info('Settings reset to defaults and essential paths reloaded');
    } catch (error) {
      logger.error('Failed to reset settings:', createErrorMetadata(error));
      throw error;
    }
  },

  exportSettings: async (): Promise<string> => {
    const { partialSettings, loadedPaths } = get();
    const { ESSENTIAL_PATHS } = await import('./settingsHelpers');

    try {
      if (loadedPaths.size === ESSENTIAL_PATHS.length) {
        logger.info('Only essential settings loaded, fetching all settings for export...');

        const allPaths = getAllAvailableSettingsPaths();
        const allSettings = await settingsApi.getSettingsByPaths(allPaths);

        return settingsApi.exportSettings(allSettings);
      } else {
        return settingsApi.exportSettings(partialSettings as unknown as Record<string, unknown>);
      }
    } catch (error) {
      logger.error('Failed to export settings:', createErrorMetadata(error));
      throw error;
    }
  },

  importSettings: async (jsonString: string): Promise<void> => {
    try {
      const importedSettings = settingsApi.importSettings(jsonString);

      const allPaths = getAllSettingsPaths(importedSettings);
      const updates: Array<{path: string, value: unknown}> = [];

      for (const path of allPaths) {
        const value = path.split('.').reduce<unknown>((obj, key) => (obj as Record<string, unknown>)?.[key], importedSettings);
        if (value !== undefined) {
          updates.push({ path, value });
        }
      }

      // The caller reloads the page next, which would cut the write off.
      if (!(await get().batchUpdate(updates))) throw new Error('they are applied in this browser, but the server did not save them');

      logger.info(`Successfully imported ${updates.length} settings using path-based updates`);
    } catch (error) {
      logger.error('Failed to import settings:', createErrorMetadata(error));
      throw error;
    }
  },
})
