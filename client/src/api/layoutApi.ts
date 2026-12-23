// The layout-mode endpoints.

import { unifiedApiClient, type ApiResponse } from '../services/api/UnifiedApiClient';

// ============================================================================
// Type Definitions (matching Rust backend)
// ============================================================================

export interface LayoutPosition {
  id: number;
  x: number;
  y: number;
  z: number;
}

export interface LayoutModeResponse {
  success: boolean;
  mode: string;
  positions?: LayoutPosition[];
  transitionMs?: number;
}

export interface LayoutMode {
  id: string;
  label: string;
  description?: string;
}

export interface LayoutModesResponse {
  modes: LayoutMode[];
}

export interface LayoutStatusResponse {
  currentMode: string;
  transitioning: boolean;
  nodeCount: number;
}

// ============================================================================
// Layout modes
// ============================================================================

/**
 * The layout modes the server stores as `physics.layoutMode` (ADR-2140) and accepts at
 * POST /api/layout/mode: the engine's `LayoutMode` serde names. There is no remapping layer:
 * each name is its own mode (`dagLeftRight` and `typeClustering` are variants of their own).
 */
export const LAYOUT_MODES = [
  'forceDirected',
  'hierarchical',
  'radial',
  'dagLeftRight',
  'typeClustering',
  'spectral',
  'clustered',
] as const;

// ============================================================================
// API Client
// ============================================================================

export const layoutApi = {
  getModes: (): Promise<ApiResponse<LayoutModesResponse>> =>
    unifiedApiClient.get('/layout/modes'),

  setMode: (
    mode: string,
    transitionMs = 500
  ): Promise<ApiResponse<LayoutModeResponse>> =>
    unifiedApiClient.post<LayoutModeResponse>('/layout/mode', {
      mode,
      transitionMs,
    }),

  getStatus: (): Promise<ApiResponse<LayoutStatusResponse>> =>
    unifiedApiClient.get('/layout/status'),

  resetLayout: (): Promise<ApiResponse<LayoutModeResponse>> =>
    unifiedApiClient.post('/layout/reset'),
};
