/** The Ask box only claims what happened. */
import React from 'react';
import { describe, it, expect, beforeEach, vi } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';

const post = vi.hoisted(() => vi.fn());
const applyWrites = vi.hoisted(() => vi.fn());
const pod = vi.hoisted(() => ({ saveGraphView: vi.fn(), loadGraphView: vi.fn(), listGraphViews: vi.fn() }));
vi.mock('../../../../services/api/UnifiedApiClient', async (orig) => ({
  ...(await orig<typeof import('../../../../services/api/UnifiedApiClient')>()),
  unifiedApiClient: { post, get: vi.fn().mockResolvedValue({ data: {} }), request: vi.fn() },
}));
vi.mock('../../../../services/jev/commandFlow', () => ({ planJevCommand: async () => null }));
vi.mock('../../../../services/SolidPodService', () => ({ default: pod }));
vi.mock('../../../control-center/state/settingWrites', async (orig) => ({
  ...(await orig<typeof import('../../../control-center/state/settingWrites')>()),
  applySettingWrites: applyWrites,
}));

import { CommandInput } from '../CommandInput';
import { OPEN_AGENT_OPS_EVENT } from '../../../control-center/agents/AgentOpsSurface';

/** Submit, then wait until the box has finished (it clears its input last). */
async function run(text: string) {
  render(<CommandInput isCollapsed={true} />);
  const input = screen.getByTestId('command-input-field') as HTMLInputElement;
  fireEvent.change(input, { target: { value: text } });
  fireEvent.submit(input.closest('form')!);
  await waitFor(() => expect(input.value).toBe(''), { timeout: 3000 });
}
const applied = () => screen.queryByText('Configuration applied');

beforeEach(() => {
  post.mockReset();
  applyWrites.mockReset();
  Object.values(pod).forEach((f) => f.mockReset());
});

describe('CommandInput outcomes', () => {
  it('a 500 from the settings assistant never shows "Configuration applied", and says what the box can do', async () => {
    post.mockRejectedValue(Object.assign(new Error('boom'), { status: 500, data: { started: false } }));
    await run('zorp the flibbertigibbet');
    expect(screen.getByText(/Settings assistant unavailable \(HTTP 500\)/)).toBeInTheDocument();
    expect(screen.getByText(/Nothing was changed\. This box understands/)).toBeInTheDocument();
    expect(applied()).toBeNull();
  });

  it('a 500 that does not say whether it was handed on claims neither', async () => {
    post.mockRejectedValue(Object.assign(new Error('boom'), { status: 500 }));
    await run('zorp the flibbertigibbet');
    expect(screen.getByText(/It is not known whether the settings assistant got the request\..* This box understands/)).toBeInTheDocument();
    expect(screen.queryByText(/Nothing was changed/)).toBeNull();
    expect(applied()).toBeNull();
  });

  it('a request handed to the assistant is reported as sent, not as applied', async () => {
    post.mockResolvedValue({ data: { data: { taskId: 'abcdef0123' } } });
    await run('zorp the flibbertigibbet');
    expect(screen.getByText(/Sent to the settings assistant \(task abcdef01\)/)).toBeInTheDocument();
    expect(applied()).toBeNull();
  });

  it('"show agents" opens Agent Ops and posts nothing', async () => {
    const opened = vi.fn();
    window.addEventListener(OPEN_AGENT_OPS_EVENT, opened);
    await run('show agents');
    window.removeEventListener(OPEN_AGENT_OPS_EVENT, opened);
    expect(opened).toHaveBeenCalledTimes(1);
    expect(post).not.toHaveBeenCalled();
    expect(applied()).toBeNull();
  });

  it('a command that writes settings still says so', async () => {
    await run('hide the labels');
    expect(applyWrites).toHaveBeenCalled();
    expect(applied()).toBeInTheDocument();
  });

  it('a node-opacity request changes nothing and does not claim to', async () => {
    await run('make the nodes 50% transparent');
    expect(screen.getByText(/Node opacity is not a setting/)).toBeInTheDocument();
    expect(applied()).toBeNull();
  });

  it('saved views: lists them', async () => {
    pod.listGraphViews.mockResolvedValue(['alpha', 'beta']);
    await run('list views');
    expect(screen.getByText('Saved views: alpha, beta')).toBeInTheDocument();
  });

  it('a Pod that could not be read is not reported as having no views', async () => {
    pod.listGraphViews.mockResolvedValue(null);
    await run('list views');
    expect(screen.getByText(/your Pod could not be read/)).toBeInTheDocument();
    expect(screen.queryByText(/No saved views were found/)).toBeNull();
  });

  it('a save the Pod refused is an error', async () => {
    pod.saveGraphView.mockResolvedValue(false);
    await run('save view as alpha');
    expect(screen.getByText(/view "alpha" was not saved/)).toBeInTheDocument();
    expect(applied()).toBeNull();
  });

  it('loading a view that does not exist is an error and writes nothing', async () => {
    pod.loadGraphView.mockResolvedValue(null);
    await run('load view alpha');
    expect(screen.getByText(/"alpha" could not be loaded: there is no such view, or your Pod could not be read/)).toBeInTheDocument();
    expect(applyWrites).not.toHaveBeenCalled();
  });
});
