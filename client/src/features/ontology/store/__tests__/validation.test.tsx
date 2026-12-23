import React from 'react';
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react';

const post = vi.hoisted(() => vi.fn());
const get = vi.hoisted(() => vi.fn());
const socket = vi.hoisted(() => ({ handlers: new Set<(m: unknown) => void>() }));
vi.mock('@/services/api/UnifiedApiClient', async (orig) => ({
  ...(await orig<typeof import('@/services/api/UnifiedApiClient')>()),
  unifiedApiClient: { post, get },
}));
vi.mock('../../../../store/websocketStore', async (orig) => ({
  ...(await orig<typeof import('../../../../store/websocketStore')>()),
  webSocketService: { onMessage: (h: (m: unknown) => void) => { socket.handlers.add(h); return () => socket.handlers.delete(h); } },
}));

import { OntologyPanel } from '../../components/OntologyPanel';
import { useOntologyStore } from '../useOntologyStore';
import { useSettingsStore } from '../../../../store/settingsStore';

const envelope = (data: unknown) => ({ data: { success: true, data } });
const report = (over: object = {}) => ({ id: 'job-1', graph_signature: 'abc', duration_ms: 12, violations: [], ...over });
let reports: unknown[];
let loaded: number;

const announce = (m: object) => act(async () => { socket.handlers.forEach((h) => h(m)); await vi.advanceTimersByTimeAsync(0); });
const settleMount = () => act(async () => { await vi.advanceTimersByTimeAsync(0); });

beforeEach(() => {
  vi.useFakeTimers();
  loaded = 1;
  reports = [];
  post.mockReset().mockResolvedValue(envelope({ jobId: 'job-1', status: 'queued' }));
  get.mockReset().mockImplementation(async (url: string) => {
    if (url === '/ontology/health') return envelope({ status: 'healthy', health: { loadedOntologies: loaded } });
    if (url === '/ontology/metrics') return envelope({ class_count: 8432, property_count: 12, axiom_count: 9000, max_depth: 7, average_branching_factor: 2.5 });
    return envelope(reports.length > 1 ? reports.shift() : reports[0]);
  });
  useOntologyStore.setState({ phase: 'none', ontologyId: null, requestedId: null, jobId: null, violations: [], error: null, finishedAt: null });
  useSettingsStore.setState({ isPowerUser: true });
});
afterEach(() => { cleanup(); vi.useRealTimers(); useSettingsStore.setState({ isPowerUser: false }); });

async function submit(id: string) {
  render(<OntologyPanel />);
  await settleMount();
  fireEvent.change(screen.getByLabelText('Ontology id'), { target: { value: id } });
  fireEvent.click(screen.getByRole('button', { name: 'Validate' }));
  await settleMount();
}

describe('ontology validation', () => {
  it('posts { ontologyId, mode } and shows the violations from the report', async () => {
    reports = [report({ graph_signature: 'pending' }), report({ violations: [{ severity: 'Error', rule: 'DisjointClasses', message: 'A and B overlap', subject: 'x:A' }] })];
    await submit('ontology_ab12');
    expect(post).toHaveBeenCalledWith('/ontology/validate', { ontologyId: 'ontology_ab12', mode: 'full' });
    expect(screen.getByRole('status')).toHaveTextContent('Validating ontology_ab12');
    await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
    expect(screen.getByRole('status')).toHaveTextContent('ontology_ab12: 1 violation');
    expect(screen.getByText('A and B overlap')).toBeInTheDocument();
  });

  it("shows the server's reason when the job fails", async () => {
    reports = [report({ graph_signature: 'failed', violations: [{ severity: 'Error', rule: 'validation_error', message: 'Ontology not found' }] })];
    await submit('nope');
    await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
    expect(screen.getByRole('status')).toHaveTextContent('Validation failed: Ontology not found');
  });

  it("reads the server's flat message, where violations is a count", async () => {
    reports = [report({ violations: [{ severity: 'Warning', rule: 'r', message: 'from the report' }] })];
    render(<OntologyPanel />);
    await settleMount();
    await announce({ type: 'ontology_validation_update', ontologyId: 'ontology_x', jobId: 'job-9', status: 'completed', violations: 1 });
    expect(get).toHaveBeenCalledWith('/ontology/reports/job-9');
    expect(screen.getByRole('status')).toHaveTextContent('ontology_x: 1 violation');
    expect(screen.getByText('from the report')).toBeInTheDocument();
  });

  it("keeps this session's result and id while another user's report is read, then swaps both together", async () => {
    reports = [report({ violations: [{ severity: 'Error', rule: 'r', message: 'from A' }] })];
    await submit('ontology-A');
    await act(async () => { await vi.advanceTimersByTimeAsync(1500); });
    expect(screen.getByRole('status')).toHaveTextContent('ontology-A: 1 violation');

    let answer!: (v: unknown) => void;
    get.mockImplementationOnce(() => new Promise((r) => { answer = r; }));
    await announce({ type: 'ontology_validation_update', ontologyId: 'ontology-B', jobId: 'job-b', status: 'completed', violations: 0 });
    expect(screen.getByRole('status')).toHaveTextContent('ontology-A: 1 violation');
    await act(async () => { answer(envelope(report({ id: 'job-b' }))); await vi.advanceTimersByTimeAsync(0); });
    expect(screen.getByRole('status')).toHaveTextContent('ontology-B: no violations found');
    expect(screen.queryByText('from A')).toBeNull();
    expect(screen.getByLabelText('Ontology id')).toHaveValue('ontology-A');
  });

  it("does not fill the id box from another user's job, or lose a result when its report fails", async () => {
    reports = [report()];
    render(<OntologyPanel />);
    await settleMount();
    await announce({ type: 'ontology_validation_update', ontologyId: 'ontology-B', jobId: 'job-b', status: 'completed' });
    expect(screen.getByLabelText('Ontology id')).toHaveValue('');
    get.mockRejectedValueOnce(new Error('gone'));
    await announce({ type: 'ontology_validation_update', ontologyId: 'ontology-C', jobId: 'job-c', status: 'completed' });
    expect(screen.getByRole('status')).toHaveTextContent('ontology-B: no violations found');
  });

  it('does not call an ontology valid before anything was validated', async () => {
    render(<OntologyPanel />);
    await settleMount();
    expect(screen.getByRole('status')).toHaveTextContent('Not validated yet');
    expect(screen.getByText('8,432')).toBeInTheDocument();
  });

  it('offers Validate only to permitted users, and only when an ontology is loaded', async () => {
    useSettingsStore.setState({ isPowerUser: false });
    const { unmount } = render(<OntologyPanel />);
    await settleMount();
    expect(screen.queryByRole('button', { name: 'Validate' })).toBeNull();
    unmount();

    useSettingsStore.setState({ isPowerUser: true });
    loaded = 0;
    render(<OntologyPanel />);
    await settleMount();
    expect(screen.getByRole('button', { name: 'Validate' })).toBeDisabled();
    expect(screen.getByText(/no ontology loaded for validation/)).toBeInTheDocument();
  });
});
