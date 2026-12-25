import React from 'react';
import { describe, it, expect, beforeEach, vi } from 'vitest';
import { act, render, screen, fireEvent, waitFor } from '@testing-library/react';

const request = vi.fn();
const applyWrites = vi.fn();
vi.mock('../../../control-center/state/settingWrites', async (orig) => ({
  ...(await orig<typeof import('../../../control-center/state/settingWrites')>()),
  applySettingWrites: (...a: unknown[]) => applyWrites(...a),
}));
vi.mock('../../../../services/api/UnifiedApiClient', () => ({
  unifiedApiClient: { post: vi.fn(async () => ({ data: {} })), get: vi.fn(async () => ({ data: {} })), request: (...a: unknown[]) => request(...a) },
}));
vi.mock('../../../../store/settingsStore', () => ({
  useSettingsStore: Object.assign(() => ({}), { getState: () => ({ get: () => undefined, set: vi.fn(), updateSettings: vi.fn() }) }),
}));
vi.mock('../../../control-center/registry/commandInputCompat', () => ({ UNIFIED_SETTINGS_CONFIG: {} }));
vi.mock('../../../control-center/registry/settingsRegistry', () => ({ ALL_PATHS: [], ALL_FIELDS: [] }));
const followUp = vi.fn(async () => 'CLIENT-SIDE ANSWER');
vi.mock('../insightRunner', () => ({ runInsightFollowUp: (...a: unknown[]) => followUp(...a) }));

import { graphDataManager } from '../../../graph/managers/graphDataManager';
import { CommandInput } from '../CommandInput';

function submit(text: string) {
  render(<CommandInput isCollapsed={true} />);
  const input = screen.getByPlaceholderText(/Configure view/i);
  fireEvent.change(input, { target: { value: text } });
  fireEvent.submit(input.closest('form')!);
}

describe('CommandInput insight intents', () => {
  beforeEach(() => { request.mockReset(); applyWrites.mockReset(); });

  it('"what are the main themes" runs community detection and colours by community, not the LLM/search path', async () => {
    submit('what are the main themes?');
    await waitFor(() => expect(request).toHaveBeenCalledWith('POST', '/analytics/community/detect', { algorithm: 'leiden', resolution: 1.0 }));
    const writes = applyWrites.mock.calls[0][0] as Array<{ path: string; value: unknown }>;
    expect(writes).toContainEqual({ path: 'visualisation.graphs.knowledge.nodes.colorScheme', value: 'community' });
    expect(await screen.findByText(/Leiden community detection/)).toBeTruthy();
  });

  it('a question containing "find" is not swallowed by the search rule', async () => {
    const seen: unknown[] = [];
    window.addEventListener('visionclaw:search', (e) => seen.push(e));
    submit('find the outliers');
    await waitFor(() => expect(request).toHaveBeenCalledWith('POST', '/analytics/anomaly/detect', expect.objectContaining({ method: 'lof' })));
    expect(seen).toHaveLength(0);
  });

  it('a failed analytics request does not block the client-side answer (unsigned viewer, 401)', async () => {
    request.mockRejectedValue(new Error('HTTP 401: Unauthorized'));
    submit('what connects blockchain and robotics?');
    expect(await screen.findByText(/CLIENT-SIDE ANSWER/)).toBeTruthy();
    expect(await screen.findByText(/401/)).toBeTruthy();
  });

  it('keeps an insight answer readable after the transient status lines have faded', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      request.mockResolvedValue({});
      submit('what connects blockchain and robotics?');
      expect(await screen.findByText(/CLIENT-SIDE ANSWER/)).toBeTruthy();
      // Status lines fade out about 4.5 s after they appear; an answer of several
      // sentences cannot be read in that time.
      await act(async () => { await vi.advanceTimersByTimeAsync(15_000); });
      expect(screen.queryByText(/^Processing:/)).toBeNull();
      expect(screen.getByText(/CLIENT-SIDE ANSWER/)).toBeTruthy();
    } finally {
      vi.useRealTimers();
    }
  });

  it('takes an answer away with a concept it names, and keeps it in a graph that still has them', async () => {
    const graph = (...labels: string[]) => act(async () => { await graphDataManager.setGraphData({ nodes: labels.map((label, i) => ({ id: String(i + 1), label, position: { x: 1, y: 1, z: 1 } })), edges: [] }); });
    await graph('Gate', 'Private plan');
    request.mockResolvedValue({});
    followUp.mockResolvedValueOnce({ text: 'It is joined by Private plan.', ids: ['2'], nodes: [{ id: '2', label: 'Private plan' }] } as never);
    submit('what connects blockchain and robotics?');
    expect(await screen.findByText(/It is joined by/)).toBeTruthy();
    await graph('Gate', 'Private plan', 'More');
    expect(screen.getByText(/It is joined by/)).toBeTruthy();
    await graph('Gate');
    expect(document.body.innerHTML).not.toContain('Private plan');
  });

  it('view commands still work: show hulls', async () => {
    submit('show hulls');
    await waitFor(() => expect(applyWrites).toHaveBeenCalled());
    expect(applyWrites.mock.calls[0][0]).toEqual([{ path: 'visualisation.clusterHulls.enabled', value: true }]);
    expect(request).not.toHaveBeenCalled();
  });
});
