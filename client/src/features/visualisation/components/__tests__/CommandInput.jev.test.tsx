import React from 'react';
import { describe, it, expect, beforeEach, vi } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';

const post = vi.fn();
const get = vi.fn();
const request = vi.fn();
const storeSet = vi.fn();
// ADR-2189: every CommandInput setting change goes through the one client write path.
const applyWrites = vi.fn();
vi.mock('../../../control-center/state/settingWrites', async (orig) => ({
  ...(await orig<typeof import('../../../control-center/state/settingWrites')>()),
  applySettingWrites: (...a: unknown[]) => applyWrites(...a),
}));

vi.mock('../../../../services/api/UnifiedApiClient', () => ({
  unifiedApiClient: {
    post: (...a: unknown[]) => post(...a),
    get: (...a: unknown[]) => get(...a),
    request: (...a: unknown[]) => request(...a),
  },
}));

vi.mock('../../../../store/settingsStore', () => ({
  useSettingsStore: Object.assign(() => ({}), {
    getState: () => ({
      get: (p: string) => (p === 'physics.repelK' ? 100 : undefined),
      set: (...a: unknown[]) => storeSet(...a),
      updateSettings: vi.fn(),
    }),
  }),
}));

vi.mock('../../../control-center/registry/commandInputCompat', () => ({ UNIFIED_SETTINGS_CONFIG: {} }));
vi.mock('../../../control-center/registry/settingsRegistry', () => ({
  ALL_PATHS: ['physics.repelK'],
  ALL_FIELDS: [{ key: 'repel', path: 'physics.repelK', label: 'Repulsion', type: 'slider', min: 0, max: 1000, step: 10 }],
}));

import { CommandInput } from '../CommandInput';
import { resetJevStatusCache } from '../../../../services/jev/jevClient';

const SETTINGS_ASSISTANT = '/bots/settings-command';

async function submit(text: string) {
  render(<CommandInput isCollapsed={true} />);
  const input = screen.getByPlaceholderText(/Configure view/i);
  fireEvent.change(input, { target: { value: text } });
  fireEvent.submit(input.closest('form')!);
}

describe('CommandInput Jev option', () => {
  beforeEach(() => {
    resetJevStatusCache();
    post.mockReset();
    get.mockReset();
    request.mockReset();
    storeSet.mockReset();
    applyWrites.mockReset();
    post.mockImplementation(async (url: string) => {
      if (url === SETTINGS_ASSISTANT) return { data: { taskId: 'abcdef012345' } };
      return { data: { used: false } };
    });
  });

  it('flag off: an unmatched command goes to the settings assistant exactly as before and never to /jev/command', async () => {
    get.mockResolvedValue({ data: { enabled: {}, available: false } });
    await submit('zorp the flibbertigibbet');
    await waitFor(() => expect(post).toHaveBeenCalledWith(SETTINGS_ASSISTANT, expect.objectContaining({ command: 'zorp the flibbertigibbet' })));
    expect(post.mock.calls.some(([u]) => u === '/jev/command')).toBe(false);
    expect(screen.queryByRole('group', { name: /Jev suggestion/i })).toBeNull();
  });

  it('Jev error: falls back to the settings assistant call', async () => {
    get.mockResolvedValue({ data: { enabled: { 'settings-patch': true }, available: true } });
    post.mockImplementation(async (url: string) => {
      if (url === '/jev/command') throw new Error('http 500');
      return { data: { taskId: 'abcdef012345' } };
    });
    await submit('zorp the flibbertigibbet');
    await waitFor(() => expect(post).toHaveBeenCalledWith(SETTINGS_ASSISTANT, expect.anything()));
  });

  it.each([
    ['a timeout', { status: 504 }, true],
    ['a lost connection', { status: 0 }, true],
    ['a failure', { status: 500, data: { success: false } }, true],
    ['a refusal', { status: 403 }, false],
    ['no task started', { status: 500, data: { started: false } }, false],
  ])('says that nothing was changed only where that is certain: %s', async (_, error, open) => {
    get.mockResolvedValue({ data: { enabled: {}, available: false } });
    post.mockRejectedValue(error);
    await submit('zorp the flibbertigibbet');
    expect(await screen.findByText(open ? /It is not known whether the settings assistant got the request/ : /Nothing was changed/)).toBeInTheDocument();
    expect(screen.queryByText(open ? /Nothing was changed/ : /It is not known/)).toBeNull();
  });

  it('an answer without a task does not say that there is none', async () => {
    get.mockResolvedValue({ data: { enabled: {}, available: false } });
    post.mockResolvedValue({ data: { success: false } });
    await submit('zorp the flibbertigibbet');
    expect(await screen.findByText(/It is not known whether the settings assistant got the request/)).toBeInTheDocument();
    expect(screen.queryByText(/Nothing was changed/)).toBeNull();
  });

  it('deterministic keyword commands never consult Jev', async () => {
    get.mockResolvedValue({ data: { enabled: { 'settings-patch': true }, available: true } });
    await submit('increase repulsion');
    // a store write through the Spread dial's transfer function, not a raw physics PUT
    await waitFor(() => expect(applyWrites).toHaveBeenCalled());
    const writes = applyWrites.mock.calls[0][0] as Array<{ path: string }>;
    // LinLog mode is the default, and scalingRatio is the repulsion it reads.
    expect(writes.map((w) => w.path)).toContain('visualisation.graphs.knowledge.physics.scalingRatio');
    expect(request).not.toHaveBeenCalled();
    expect(get).not.toHaveBeenCalled();
    expect(post.mock.calls.some(([u]) => u === '/jev/command')).toBe(false);
  });

  it('accept: shows a reviewed patch, does NOT call the assistant, and Apply uses the settings store', async () => {
    get.mockResolvedValue({ data: { enabled: { 'settings-patch': true, 'action-class': true }, available: true } });
    post.mockImplementation(async (url: string) => {
      if (url === '/jev/command') {
        return { data: { used: true, actionClass: { id: 'persistent_setting', confidence: 0.9 }, setting: { id: 'physics.repelK', confidence: 0.9 } } };
      }
      return { data: { taskId: 'x' } };
    });
    await submit('set the node push to 300');
    const panel = await screen.findByRole('group', { name: /Jev suggestion/i });
    expect(panel.textContent).toContain('Repulsion');
    expect(panel.textContent).toContain('300');
    expect(post.mock.calls.some(([u]) => u === SETTINGS_ASSISTANT)).toBe(false);
    expect(applyWrites).not.toHaveBeenCalled(); // proposal only until the user clicks
    fireEvent.click(screen.getByText('Apply'));
    expect(applyWrites).toHaveBeenCalledWith([{ path: 'physics.repelK', value: 300 }]);
  });

  it('review can fall through to the assistant on request', async () => {
    get.mockResolvedValue({ data: { enabled: { 'action-class': true }, available: true } });
    post.mockImplementation(async (url: string) =>
      url === '/jev/command'
        ? { data: { used: true, actionClass: { id: 'temporary_physics_action', confidence: 0.9 } } }
        : { data: { taskId: 'x' } });
    await submit('pause everything');
    await screen.findByRole('group', { name: /Jev suggestion/i });
    expect(post.mock.calls.some(([u]) => u === SETTINGS_ASSISTANT)).toBe(false);
    fireEvent.click(screen.getByText(/Ask the settings assistant instead/i));
    await waitFor(() => expect(post).toHaveBeenCalledWith(SETTINGS_ASSISTANT, expect.objectContaining({ command: 'pause everything' })));
  });
});

describe('CommandInput: node opacity is not a setting', () => {
  beforeEach(() => {
    resetJevStatusCache();
    post.mockReset().mockResolvedValue({ data: { taskId: 'abcdef012345' } });
    get.mockReset().mockResolvedValue({ data: { enabled: {}, available: false } });
    applyWrites.mockReset();
  });

  it('a node-opacity command writes nothing and says the setting does not exist', async () => {
    await submit('make the nodes 50% transparent');
    await screen.findByText(/Node opacity is not a setting/i);
    const paths = applyWrites.mock.calls.flatMap((c) => (c[0] as Array<{ path: string }>).map((w) => w.path));
    expect(paths).not.toContain('visualisation.graphs.knowledge.nodes.opacity');
  });

  it('an edge-opacity command still writes Edge Opacity', async () => {
    await submit('make the edges 50% transparent');
    await waitFor(() => expect(applyWrites).toHaveBeenCalled());
    const paths = applyWrites.mock.calls.flatMap((c) => (c[0] as Array<{ path: string }>).map((w) => w.path));
    expect(paths).toContain('visualisation.graphs.knowledge.edges.opacity');
    expect(paths).toContain('visualisation.graphView.overviewEdges.opacity');
  });
});
