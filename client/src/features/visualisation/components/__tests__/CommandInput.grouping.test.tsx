import React from 'react';
import { describe, it, expect, beforeEach, vi } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';

const run = vi.hoisted(() => vi.fn());
const applyWrites = vi.hoisted(() => vi.fn());
vi.mock('../../../control-center/hooks/useGroupingRun', () => ({ runGrouping: run }));
vi.mock('../../../control-center/state/settingWrites', async (orig) => ({
  ...(await orig<typeof import('../../../control-center/state/settingWrites')>()),
  applySettingWrites: applyWrites,
}));

import { CommandInput } from '../CommandInput';

function submit(text: string) {
  render(<CommandInput isCollapsed={true} />);
  const input = screen.getByTestId('command-input-field');
  fireEvent.change(input, { target: { value: text } });
  fireEvent.submit(input.closest('form')!);
}
const written = () => applyWrites.mock.calls.flatMap(([w]) => w as Array<{ path: string; value: unknown }>);

describe('CommandInput grouping phrases', () => {
  beforeEach(() => { run.mockReset(); applyWrites.mockReset(); });

  it('"group by topic" runs a grouping, then colours by what that run wrote', async () => {
    run.mockResolvedValue({ ok: true, message: 'Grouping finished (communities)' });
    submit('group by topic');
    expect(await screen.findByText('Grouping finished (communities)')).toBeInTheDocument();
    expect(run).toHaveBeenCalledWith('communities', { resolution: 1.0 });
    await waitFor(() => expect(written()).toContainEqual({ path: 'visualisation.graphView.explore.colorBy', value: 'community' }));
  });

  it('a failed run stops the command: nothing is recoloured and its reason is shown', async () => {
    run.mockResolvedValue({ ok: false, message: 'Grouping failed: no GPU' });
    submit('group by topic');
    expect(await screen.findByText(/Grouping failed: no GPU/)).toBeInTheDocument();
    expect(applyWrites).not.toHaveBeenCalled();
    expect(screen.queryByText('Configuration applied')).toBeNull();
  });
});
