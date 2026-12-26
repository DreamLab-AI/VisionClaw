/**
 * Solid Pod Service
 *
 * Orchestration entry-point for VisionClaw's Solid Pod integration.
 * Delegates all protocol-level work to focused sub-modules:
 *
 *   solidPod/ldpClient.ts        — LDP CRUD, auth headers, path helpers
 *   solidPod/podNotifications.ts — WebSocket notifications (solid-0.1)
 */

import { createLogger } from '../utils/loggerConfig';

import {
  SOLID_POD_BASE_URL,
  JsonLdDocument,
  sanitizePreferenceKey,
  fetchWithAuth,
  resolvePath,
  fetchJsonLd,
  putResource,
  postResource,
  deleteResource,
} from './solidPod/ldpClient';
import { nostrAuth } from './nostrAuthService';

import {
  podNotificationManager,
  SolidNotification,
} from './solidPod/podNotifications';

// Re-export types consumed by other modules
export type {
  JsonLdDocument,
  SolidNotification,
};

const logger = createLogger('SolidPodService');

// ---------------------------------------------------------------------------
// Pod-level interfaces
// ---------------------------------------------------------------------------

export interface PodStructure {
  profile: string;
  ontology_contributions: string;
  ontology_proposals: string;
  ontology_annotations: string;
  preferences: string;
  inbox: string;
}

export interface PodInfo {
  exists: boolean;
  podUrl?: string;
  webId?: string;
  suggestedUrl?: string;
  structure?: PodStructure;
}

export interface PodCreationResult {
  success: boolean;
  podUrl?: string;
  webId?: string;
  created?: boolean;
  structure?: PodStructure;
  error?: string;
}

export interface PodInitResult {
  success: boolean;
  podUrl?: string;
  webId?: string;
  created: boolean;
  structure?: PodStructure;
  npub?: string;
  error?: string;
}

/** The file a view is kept in. In an address `?` and `#` would end the name, and nginx refuses a lone `%`. */
const viewFile = (name: string): string => `${sanitizePreferenceKey(name).replace(/[%?#]/g, (c) => encodeURIComponent(c))}.jsonld`;

// ---------------------------------------------------------------------------
// Service
// ---------------------------------------------------------------------------

class SolidPodService {
  private static instance: SolidPodService;
  // ADR-2100: the ONE JSS notification socket, shared with the Zustand
  // WebSocket store. Not a private instance — a second one would recreate the
  // duplicate-client divergence this consolidated.
  private readonly notifications = podNotificationManager;

  private constructor() {}

  public static getInstance(): SolidPodService {
    if (!SolidPodService.instance) {
      SolidPodService.instance = new SolidPodService();
    }
    return SolidPodService.instance;
  }

  // =========================================================================
  // Pod lifecycle
  // =========================================================================

  public async checkPodExists(): Promise<PodInfo> {
    try {
      const response = await fetchWithAuth(`${SOLID_POD_BASE_URL}/pods/check`);
      if (!response.ok) throw new Error(`Failed to check pod: ${response.status}`);
      return await response.json();
    } catch (error) {
      logger.error('Failed to check pod existence', { error });
      return { exists: false };
    }
  }

  public async initPod(): Promise<PodInitResult> {
    try {
      const response = await fetchWithAuth(`${SOLID_POD_BASE_URL}/pods/init`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({}),
      });
      if (!response.ok) {
        const error = await response.json().catch(() => ({ error: 'Initialization failed' }));
        return { success: false, created: false, error: error.error || 'Pod initialization failed' };
      }
      const result = await response.json();
      logger.info('Pod initialized', { podUrl: result.pod_url, created: result.created });
      return {
        success: true,
        podUrl: result.pod_url,
        webId: result.webid,
        created: result.created,
        structure: result.structure,
      };
    } catch (error) {
      logger.error('Failed to initialize pod', { error });
      return { success: false, created: false, error: error instanceof Error ? error.message : 'Unknown error' };
    }
  }

  /**
   * Work in the pod of whoever is signed in now. Its folders are asked for first, and that takes a while:
   * if somebody else is signed in by then, or nobody, the work is not begun. `work` starts its request at
   * once, and `fetchWithAuth` keeps that one to its person. `none` is the answer when there is no pod.
   */
  private async inOwnPod<T>(none: T, work: (structure: PodStructure) => Promise<T>): Promise<T> {
    const who = nostrAuth.getCurrentUser()?.pubkey;
    const { structure } = await this.initPod();
    if (nostrAuth.getCurrentUser()?.pubkey !== who) throw new Error('The person signed in has changed.');
    if (!structure) { logger.error('No pod to work in'); return none; }
    return work(structure);
  }

  /** The same for reading: what is still on its way when the person changes is not given to the next one. */
  private async readOwnPod<T>(none: T, work: (structure: PodStructure) => Promise<T>): Promise<T> {
    const who = nostrAuth.getCurrentUser()?.pubkey;
    const found = await this.inOwnPod(none, work);
    if (nostrAuth.getCurrentUser()?.pubkey !== who) throw new Error('The person signed in has changed.');
    return found;
  }

  // =========================================================================
  // Graph views
  // =========================================================================

  public async saveGraphView(name: string, viewData: {
    camera?: { x: number; y: number; z: number; fov?: number };
    filters?: Record<string, unknown>;
    physics?: Record<string, unknown>;
    clusters?: Record<string, unknown>;
    pinnedNodes?: number[];
    nodeTypeVisibility?: Record<string, boolean>;
  }): Promise<boolean> {
    const file = viewFile(name);
    const success = await this.inOwnPod(false, (structure) =>
      putResource(`${structure.preferences}graph-views/${file}`, {
        '@context': 'https://schema.org',
        '@type': 'ViewAction',
        '@id': `#${file.slice(0, -'.jsonld'.length)}`,
        name,
        dateCreated: new Date().toISOString(),
        ...viewData,
      }));
    if (success) logger.info(`Graph view "${name}" saved to Pod`);
    return success;
  }

  public async loadGraphView(name: string): Promise<Record<string, unknown> | null> {
    return this.readOwnPod<Record<string, unknown> | null>(null, async (structure) => {
      try {
        const folder = `${structure.preferences}graph-views/`;
        const load = (file: string) => fetchJsonLd(folder + file) as Promise<Record<string, unknown>>;
        const who = nostrAuth.getCurrentUser()?.pubkey;
        return await load(viewFile(name)).catch(async (e: Error) => {
          // Before its name was escaped, a view with one of these signs went into a file of a shorter or another
          // name. It stays there; which view that file holds, only the name inside it tells.
          if (!/[%?#]/.test(name) || !e.message.endsWith(': 404') || nostrAuth.getCurrentUser()?.pubkey !== who) throw e;
          const old = await load(`${sanitizePreferenceKey(name)}.jsonld`);
          if (old.name !== name) throw e;
          return old;
        });
      } catch { logger.warn(`Graph view "${name}" not found in Pod`); return null; }
    });
  }

  /** Names of the saved views, or null when the Pod could not be read. */
  public async listGraphViews(): Promise<string[] | null> {
    return this.readOwnPod<string[] | null>(null, async (structure) => {
      try {
        const response = await fetchWithAuth(resolvePath(`${structure.preferences}graph-views/`), {
          headers: { Accept: 'application/ld+json' },
        });
        // The folder is created by the first save, so a missing one holds no views.
        if (response.status === 404) return [];
        if (!response.ok) return null;
        const data = await response.json();
        const contains = data['ldp:contains'] || data['contains'] || [];
        const items: Array<{ '@id'?: string; url?: string }> = Array.isArray(contains) ? contains : [contains];
        // The server lists file names as they are, not as they stand in an address.
        return items
          .map((item) => { const url = item['@id'] || item.url || ''; const m = url.match(/\/([^/]+)\.jsonld$/); return m ? m[1] : ''; })
          .filter(Boolean);
      } catch { return null; }
    });
  }

  // =========================================================================
  // LDP public facade
  // =========================================================================

  public async fetchJsonLd(resourcePath: string): Promise<JsonLdDocument> { return fetchJsonLd(resourcePath); }
  public async putResource(resourcePath: string, data: JsonLdDocument | string, contentType: 'application/ld+json' | 'text/turtle' = 'application/ld+json'): Promise<boolean> { return putResource(resourcePath, data, contentType); }
  public async postResource(containerPath: string, data: JsonLdDocument, slug?: string): Promise<string | null> { return postResource(containerPath, data, slug); }
  public async deleteResource(resourcePath: string): Promise<boolean> { return deleteResource(resourcePath); }

  // =========================================================================
  // WebSocket notifications facade
  // =========================================================================

  public connectWebSocket(): void { void this.notifications.connect(); }
  public disconnect(): void { this.notifications.disconnect(); }

  public subscribe(resourceUrl: string, callback: (n: SolidNotification) => void): () => void {
    return this.notifications.subscribe(resourceUrl, callback);
  }
}

const solidPodService = SolidPodService.getInstance();
export default solidPodService;
