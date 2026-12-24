import { createLogger } from '../utils/loggerConfig';
import { settingsApi } from '../api/settingsApi';
import { settingsRetryManager } from './settingsRetryManager';
import { useSettingsSyncStatus, type UnsavedReason } from './settingsSyncStatus';
import { currentWriter, dropQueuedWrites, inOrder, limited } from './settingsWriteOrder';
import { serverBucketForPath } from '../api/settings/schemaMappings';

interface BatchOperation {
  path: string;
  value: any;
}

const logger = createLogger('AutoSaveManager');


export class AutoSaveManager {
  private pendingChanges: Map<string, any> = new Map();
  /** The last value chosen for each path, sent or not. */
  private latest: Map<string, any> = new Map();
  private saveDebounceTimer: NodeJS.Timeout | null = null;
  private isInitialized: boolean = false;
  private _syncEnabled: boolean = true;
  private readonly DEBOUNCE_DELAY = 500;

  /** Whether settings changes are synced to the server (true) or local-only (false) */
  get syncEnabled(): boolean { return this._syncEnabled; }
  setSyncEnabled(enabled: boolean) {
    this._syncEnabled = enabled;
    logger.info(`Settings sync ${enabled ? 'ENABLED' : 'DISABLED (local-only mode)'}`);
    if (!enabled) {
      if (this.saveDebounceTimer) {
        clearTimeout(this.saveDebounceTimer);
        this.saveDebounceTimer = null;
      }
      // Pending changes stay in this browser only: say so rather than dropping them silently.
      this.markUnsaved([...this.pendingChanges.keys()], 'sync-off');
      this.pendingChanges.clear();
    }
  }

  private readonly CLIENT_ONLY_PATHS = [
    'auth.nostr.connected',
    'auth.nostr.publicKey',
  ];


  private isClientOnlyPath(path: string): boolean {
    return this.CLIENT_ONLY_PATHS.some(clientPath =>
      path === clientPath || path.startsWith(clientPath + '.')
    );
  }

  setInitialized(initialized: boolean) {
    logger.debug(`[SETTINGS-DIAG] autoSaveManager.setInitialized(${initialized})`);
    this.isInitialized = initialized;
    // Changes made before the store finished loading were held, not dropped: send them now.
    if (initialized && this._syncEnabled && this.pendingChanges.size > 0) this.scheduleFlush();
  }

  /** Record changes the server does not have, so the user sees them and a reload keeps them. */
  private markUnsaved(paths: string[], reason: UnsavedReason) {
    const serverPaths = paths.filter((p) => serverBucketForPath(p) !== null);
    if (serverPaths.length === 0) return;
    useSettingsSyncStatus.getState().markUnsaved(serverPaths, reason);
    logger.warn(`Settings not saved to the server (${reason}): ${serverPaths.join(', ')}`);
  }

  queueChange(path: string, value: any) {
    this.queueChanges(new Map([[path, value]]));
  }


  queueChanges(changes: Map<string, any>) {
    const paths = [...changes.keys()].filter((path) => !this.isClientOnlyPath(path));
    if (paths.length === 0) return;
    this.supersede(new Map(paths.map((path) => [path, changes.get(path)])));
    if (!this._syncEnabled) {
      this.markUnsaved(paths, 'sync-off');
      return;
    }
    for (const path of paths) this.pendingChanges.set(path, changes.get(path));
    if (!this.isInitialized) {
      // Held until setInitialized(true); flagged meanwhile.
      this.markUnsaved(paths, 'not-ready');
      return;
    }
    logger.debug(`[SETTINGS-DIAG] autoSaveManager.queueChanges: ${paths.length} changes`, paths);
    this.scheduleFlush();
  }


  /** These values replace every older one still waiting to be sent. */
  supersede(changes: Map<string, any>) {
    for (const [path, value] of changes) {
      this.latest.set(path, value);
      this.pendingChanges.delete(path);
    }
    settingsRetryManager.forget([...changes.keys()]);
  }


  /** The settings were reset: nothing chosen before may be sent any more. */
  discardAll() {
    this.pendingChanges.clear();
    this.latest.clear();
    settingsRetryManager.clear();
    useSettingsSyncStatus.getState().clear();
  }


  /**
   * The person has changed: what they chose is not sent as the next one's choice.
   * Returns how many of their changes the server never got.
   */
  endStay(): number {
    const { unsaved } = useSettingsSyncStatus.getState();
    // A refused value was put back already.
    const dropped = new Set([...this.pendingChanges.keys(), ...Object.keys(unsaved).filter((path) => unsaved[path] !== 'rejected')]);
    dropQueuedWrites();
    if (this.saveDebounceTimer) clearTimeout(this.saveDebounceTimer);
    this.saveDebounceTimer = null;
    this.discardAll();
    return dropped.size;
  }


  private isLatest = ({ path, value }: BatchOperation) => Object.is(this.latest.get(path), value);


  private scheduleFlush() {
    if (this.saveDebounceTimer) {
      clearTimeout(this.saveDebounceTimer);
    }

    this.saveDebounceTimer = setTimeout(() => {
      this.flushPendingChanges().catch(() => { /* dropped with its person */ });
    }, this.DEBOUNCE_DELAY);
  }


  async forceFlush(): Promise<void> {
    if (this.saveDebounceTimer) {
      clearTimeout(this.saveDebounceTimer);
      this.saveDebounceTimer = null;
    }
    await this.flushPendingChanges();
  }


  private flushPendingChanges(): Promise<void> {
    return inOrder(() => this.sendPendingChanges());
  }


  private async sendPendingChanges(): Promise<void> {
    if (this.pendingChanges.size === 0) return;

    const sent: BatchOperation[] = Array.from(this.pendingChanges.entries())
      .map(([path, value]) => ({ path, value }));

    const writer = currentWriter();
    // Clear pending immediately to avoid re-sending on next flush
    this.pendingChanges.clear();

    logger.debug(`[SETTINGS-DIAG] autoSaveManager.flush: ${sent.length} changes`, sent.map(u => `${u.path}=${JSON.stringify(u.value)}`));

    try {
      await limited(settingsApi.updateSettingsByPaths(sent));
      logger.debug(`[SETTINGS-DIAG] autoSaveManager.flush SUCCESS: ${sent.length} changes sent to server`);
      useSettingsSyncStatus.getState().markSaved(sent.filter(this.isLatest).map((u) => u.path));
    } catch (error) {
      if (writer !== currentWriter()) return;
      // A path changed again while this was in flight is the newer change's business.
      const updates = sent.filter(this.isLatest);
      if (updates.length === 0) return;
      // ADR-2192: the server refused the values (validation, HTTP 400). Retrying would resend
      // a value it will always refuse while the control keeps showing it, so revert the store
      // to what the server holds instead.
      if (httpStatus(error) === 400) {
        const paths = updates.map((u) => u.path);
        this.markUnsaved(paths, 'rejected');
        try {
          // Lazy: the store imports this module, so a static import would be a cycle.
          const { useSettingsStore } = await import('./settingsStore');
          await limited(useSettingsStore.getState().reloadFromServer(paths));
        } catch (reloadError) {
          logger.warn('Could not revert refused settings to the server values', reloadError);
        }
        return;
      }
      this.markUnsaved(updates.map((u) => u.path), 'failed');
      // This person's role may not write these: the change stays in this browser, shown as
      // unsaved. Asking again would only be refused again.
      if (httpStatus(error) === 403) return;

      // Delegate all failed updates to the centralized retry manager
      for (const { path, value } of updates) {
        settingsRetryManager.addFailedUpdate(
          path,
          value,
          error instanceof Error ? error.message : 'Auto-save flush failed'
        );
      }
    }
  }


  hasPendingChanges(): boolean {
    return this.pendingChanges.size > 0;
  }


  getPendingCount(): number {
    return this.pendingChanges.size;
  }
}

/** The HTTP status an API error carries, if it has one. */
export function httpStatus(error: unknown): number | undefined {
  const status = (error as { status?: unknown } | null | undefined)?.status;
  return typeof status === 'number' ? status : undefined;
}

// Export singleton instance
export const autoSaveManager = new AutoSaveManager();
