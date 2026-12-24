import { createLogger } from '../utils/loggerConfig';
import { settingsApi } from '../api/settingsApi';
import { SettingsPath } from '../features/settings/config/settings';
import { inOrder, limited } from './settingsWriteOrder';
import { useSettingsSyncStatus } from './settingsSyncStatus';

const logger = createLogger('SettingsRetryManager');

interface RetryableUpdate {
  path: SettingsPath;
  value: any;
  attempts: number;
  lastAttempt: number;
  error?: string;
}

export class SettingsRetryManager {
  private retryQueue: Map<SettingsPath, RetryableUpdate> = new Map();
  private retryInterval: number | null = null;
  private retrying = false;
  /** With the back-off below, about nine minutes: longer than a restart or a rate limit. */
  private maxRetries = 20;
  private baseRetryDelay = 1000;
  private maxRetryDelay = 30000;

  constructor() {
    // Don't start the processor eagerly -- it auto-starts when items are added
  }


  addFailedUpdate(path: SettingsPath, value: any, error?: string) {
    // A new value starts afresh; the attempts belonged to the one it replaces.
    const queued = this.retryQueue.get(path);
    const existing = queued && Object.is(queued.value, value) ? queued : undefined;

    if (existing && existing.attempts >= this.maxRetries) {
      logger.warn(`Max retries reached for path: ${path}`);
      return;
    }

    this.retryQueue.set(path, {
      path,
      value,
      attempts: existing ? existing.attempts + 1 : 1,
      lastAttempt: Date.now(),
      error
    });

    logger.info(`Added failed update to retry queue: ${path} (attempt ${this.retryQueue.get(path)!.attempts})`);

    // Auto-start the processor if it was stopped (e.g. queue was previously empty)
    this.startRetryProcessor();
  }


  private async processRetryQueue() {
    if (this.retryQueue.size === 0) {
      // Auto-stop the interval when there is nothing to retry
      this.stopRetryProcessor();
      return;
    }

    const now = Date.now();
    const updates: RetryableUpdate[] = [];


    this.retryQueue.forEach((update) => {
      const delay = this.calculateRetryDelay(update.attempts);
      if (now - update.lastAttempt >= delay) {
        updates.push(update);
      }
    });

    if (updates.length === 0) return;

    logger.info(`Processing ${updates.length} retryable updates`);


    if (updates.length === 1) {
      await this.sendAlone(updates[0]);
    } else {
      try {
        await limited(settingsApi.updateSettingsByPaths(updates.map(({ path, value }) => ({ path, value }))));
        this.saved(updates);
      } catch (error) {
        logger.error('Batch retry failed:', error);
        if (isRefusal(error)) {
          // One refused setting must not hold back the others.
          for (const update of updates) await this.sendAlone(update);
        } else {
          updates.forEach((update) => this.failed(update, error));
        }
      }
    }

    this.retryQueue.forEach((update, path) => {
      if (update.attempts >= this.maxRetries) {
        logger.error(`Giving up on path ${path} after ${update.attempts} attempts`);
        this.retryQueue.delete(path);


        window.dispatchEvent(new CustomEvent('settings-retry-failed', {
          detail: { path, value: update.value, error: update.error }
        }));
      }
    });
  }


  /** A newer value for these paths is on its way: an older one, or one inside them, must not follow it. */
  forget(paths: string[]) {
    for (const queued of [...this.retryQueue.keys()]) {
      if (paths.some((path) => queued === path || queued.startsWith(`${path}.`))) this.retryQueue.delete(queued);
    }
  }


  clear() {
    this.retryQueue.clear();
  }


  private async sendAlone(update: RetryableUpdate) {
    // Forgotten while the ones before it were sent.
    if (this.retryQueue.get(update.path) !== update) return;
    try {
      await limited(settingsApi.updateSettingByPath(update.path, update.value));
      this.saved([update]);
    } catch (error) {
      logger.error(`Retry failed for path ${update.path}:`, error);
      this.failed(update, error);
    }
  }


  private saved(updates: RetryableUpdate[]) {
    // One that was forgotten or replaced meanwhile says nothing about the newer value.
    const current = updates.filter((update) => this.retryQueue.get(update.path) === update);
    current.forEach(({ path }) => this.retryQueue.delete(path));
    useSettingsSyncStatus.getState().markSaved(current.map(({ path }) => path));
    logger.info(`Retried and saved: ${current.map(({ path }) => path).join(', ')}`);
  }


  private failed(update: RetryableUpdate, error: unknown) {
    update.lastAttempt = Date.now();
    // Asking again for what was refused only gets the same answer.
    update.attempts = isRefusal(error) ? this.maxRetries : update.attempts + 1;
    update.error = error instanceof Error ? error.message : 'Unknown error';
  }


  private calculateRetryDelay(attempts: number): number {
    const delay = Math.min(
      this.baseRetryDelay * Math.pow(2, attempts - 1),
      this.maxRetryDelay
    );

    return delay + Math.random() * 1000;
  }


  private startRetryProcessor() {
    if (this.retryInterval) return;

    this.retryInterval = window.setInterval(() => {
      if (this.retrying) return;
      this.retrying = true;
      inOrder(() => this.processRetryQueue())
        .catch(error => logger.error('Error in retry processor:', error))
        .finally(() => { this.retrying = false; });
    }, 5000);
  }


  stopRetryProcessor() {
    if (this.retryInterval) {
      clearInterval(this.retryInterval);
      this.retryInterval = null;
    }
  }


  getRetryStatus(): {
    queueSize: number;
    items: Array<{ path: string; attempts: number; error?: string }>
  } {
    const items = Array.from(this.retryQueue.entries()).map(([path, update]) => ({
      path,
      attempts: update.attempts,
      error: update.error
    }));

    return {
      queueSize: this.retryQueue.size,
      items
    };
  }
}

/** The value (400) or the role (403) was refused, as opposed to a server that could not answer. */
function isRefusal(error: unknown): boolean {
  const status = (error as { status?: unknown } | null)?.status;
  return status === 400 || status === 403;
}

// Export singleton instance
export const settingsRetryManager = new SettingsRetryManager();

// HMR cleanup: stop interval on hot-module dispose to prevent leaked timers
if (import.meta.hot) {
  import.meta.hot.dispose(() => {
    settingsRetryManager.stopRetryProcessor();
  });
}
