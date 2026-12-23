// agents-3: the panel says the roster is unavailable rather than passing off old records as current.
import { describe, it, expect, vi, afterEach } from 'vitest';
import React from 'react';
import { render, screen, cleanup } from '@testing-library/react';

const status = vi.hoisted(() => ({ error: null as Error | null }));
vi.mock('../contexts/BotsDataContext', () => ({
  useBotsDataOptional: () => ({ botsData: { agents: [] }, pollingStatus: status }),
}));
vi.mock('../../../services/api/UnifiedApiClient', () => ({ unifiedApiClient: { getData: vi.fn(async () => ({})) } }));

import { SwarmObservabilityPanel } from '../components/SwarmObservabilityPanel';

describe('roster availability', () => {
  afterEach(cleanup);

  it('says nothing while polls succeed', () => {
    status.error = null;
    render(<SwarmObservabilityPanel />);
    expect(screen.queryByRole('status')).toBeNull();
  });

  it('announces an unavailable roster', () => {
    status.error = new Error('down');
    render(<SwarmObservabilityPanel />);
    expect(screen.getByRole('status')).toHaveTextContent(/roster unavailable/i);
  });
});
