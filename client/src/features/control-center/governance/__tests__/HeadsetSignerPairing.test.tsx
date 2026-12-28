// The headset signer panel pairs, lists, refuses a nostrconnect URI locally,
// shows server refusals in words, and unpairs.

import React from 'react';
import { encode } from 'uqr';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent, waitFor, cleanup } from '@testing-library/react';

const { getDataSpy, postSpy, deleteSpy } = vi.hoisted(() => ({
  getDataSpy: vi.fn(),
  postSpy: vi.fn(),
  deleteSpy: vi.fn(),
}));

vi.mock('../../../../services/api/UnifiedApiClient', () => ({
  unifiedApiClient: {
    getData: (...args: unknown[]) => getDataSpy(...args),
    post: (...args: unknown[]) => postSpy(...args),
    delete: (...args: unknown[]) => deleteSpy(...args),
  },
}));

import { HeadsetSignerPairing } from '../HeadsetSignerPairing';

const DEVICE = 'ab'.repeat(32);
const SIGNER = 'cd'.repeat(32);
const pairingRow = {
  device_pubkey: DEVICE,
  human_pubkey: 'ef'.repeat(32),
  signer_pubkey: SIGNER,
  relays: ['wss://relay.example'],
  client_pubkey: '12'.repeat(32),
};

function apiError(status: number, code: string, message: string) {
  return Object.assign(new Error(message), { isApiError: true, status, data: { success: false, code, error: message } });
}

async function open() {
  render(<HeadsetSignerPairing />);
  fireEvent.click(screen.getByTestId('headset-signer-indicator'));
  await waitFor(() => expect(screen.queryByText('Loading paired headsets…')).toBeNull());
}

function fill(device: string, uri: string, code = 'K7QM-2XWP') {
  fireEvent.change(screen.getByTestId('headset-device-key'), { target: { value: device } });
  fireEvent.change(screen.getByTestId('headset-bunker-uri'), { target: { value: uri } });
  fireEvent.change(screen.getByTestId('headset-device-code'), { target: { value: code } });
}

beforeEach(() => {
  cleanup();
  getDataSpy.mockReset();
  postSpy.mockReset();
  deleteSpy.mockReset();
  getDataSpy.mockResolvedValue({ pairings: [] });
});

describe('HeadsetSignerPairing', () => {
  it('pairs a headset, waits on the signer, and lists the new pairing', async () => {
    let resolvePost: (v: unknown) => void = () => {};
    postSpy.mockReturnValue(new Promise((r) => { resolvePost = r; }));
    await open();
    expect(screen.getByText('No headsets paired.')).toBeTruthy();

    fill(DEVICE.toUpperCase(), 'bunker://abc?relay=wss%3A%2F%2Frelay.example');
    fireEvent.click(screen.getByTestId('headset-pair'));

    await screen.findByText('Waiting for your signer: approve the connection there');
    expect(postSpy).toHaveBeenCalledTimes(1);
    expect(postSpy.mock.calls[0][0]).toBe('/broker/headset-signer/pairings');
    expect(postSpy.mock.calls[0][1]).toEqual({
      device_pubkey: DEVICE,
      bunker_uri: 'bunker://abc?relay=wss%3A%2F%2Frelay.example',
      device_code: 'K7QM2XWP',
    });

    resolvePost({ data: pairingRow, status: 201 });
    const item = await screen.findByTestId('headset-pairing');
    expect(item.textContent).toContain('wss://relay.example');
    expect(item.querySelector(`[title="${DEVICE}"]`)).toBeTruthy();
    expect(item.querySelector(`[title="${SIGNER}"]`)).toBeTruthy();
    expect((screen.getByTestId('headset-device-key') as HTMLInputElement).value).toBe('');
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('shows the signer mismatch as an alert in plain words', async () => {
    postSpy.mockRejectedValue(apiError(409, 'signer_user_mismatch', 'raw server text'));
    await open();
    fill(DEVICE, 'bunker://abc');
    fireEvent.click(screen.getByTestId('headset-pair'));
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('different person');
    expect(alert.textContent).not.toContain('raw server text');
    expect(screen.queryByTestId('headset-pairing')).toBeNull();
  });

  it('refuses a missing or malformed pairing code without calling the server', async () => {
    await open();
    fill(DEVICE, 'bunker://abc', 'K7QM-2XW0');
    fireEvent.click(screen.getByTestId('headset-pair'));
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('pairing code');
    expect(postSpy).not.toHaveBeenCalled();
  });

  it('explains a device_proof_required refusal', async () => {
    postSpy.mockRejectedValue(apiError(403, 'device_proof_required', 'raw'));
    await open();
    fill(DEVICE, 'bunker://abc');
    fireEvent.click(screen.getByTestId('headset-pair'));
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('ask the headset for a new one');
    expect(alert.textContent).not.toContain('raw');
  });

  it('explains a device_paired_to_other refusal', async () => {
    postSpy.mockRejectedValue(apiError(409, 'device_paired_to_other', 'raw'));
    await open();
    fill(DEVICE, 'bunker://abc');
    fireEvent.click(screen.getByTestId('headset-pair'));
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('paired to someone else');
  });

  it('refuses a nostrconnect URI without calling the server', async () => {
    await open();
    fill(DEVICE, 'nostrconnect://abc?relay=wss%3A%2F%2Fr');
    fireEvent.click(screen.getByTestId('headset-pair'));
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('bunker://');
    expect(postSpy).not.toHaveBeenCalled();
  });

  it('unpairs a listed headset', async () => {
    getDataSpy.mockResolvedValue({ pairings: [pairingRow] });
    deleteSpy.mockResolvedValue({ data: null, status: 204 });
    await open();
    await screen.findByTestId('headset-pairing');

    fireEvent.click(screen.getByRole('button', { name: /Unpair headset/ }));
    await waitFor(() => expect(screen.queryByTestId('headset-pairing')).toBeNull());
    expect(deleteSpy).toHaveBeenCalledWith(`/broker/headset-signer/pairings/${DEVICE}`);
  });

  it('reports a failed unpair and keeps the headset listed', async () => {
    getDataSpy.mockResolvedValue({ pairings: [pairingRow] });
    deleteSpy.mockRejectedValue(apiError(503, 'headset_signer_unavailable', 'x'));
    await open();
    await screen.findByTestId('headset-pairing');
    fireEvent.click(screen.getByRole('button', { name: /Unpair headset/ }));
    const alert = await screen.findByRole('alert');
    expect(alert.textContent).toContain('not available');
    expect(screen.getByTestId('headset-pairing')).toBeTruthy();
  });

  it('pairs by code: shows the code, polls, and lists the paired headset', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      postSpy.mockResolvedValue({
        data: { pairing_id: 'p1', uri: 'nostrconnect://abc?secret=s', state: 'waiting', expires_in_secs: 300 },
        status: 202,
      });
      await open();
      fireEvent.change(screen.getByTestId('headset-device-key'), { target: { value: DEVICE } });
      fireEvent.change(screen.getByTestId('headset-device-code'), { target: { value: 'k7qm 2xwp' } });
      fireEvent.change(screen.getByTestId('headset-code-relays'), { target: { value: 'wss://relay.example' } });
      fireEvent.click(screen.getByTestId('headset-code-start'));

      const uri = (await screen.findByTestId('headset-code-uri')) as HTMLTextAreaElement;
      expect(uri.value).toBe('nostrconnect://abc?secret=s');
      // The same code as a picture the signer's camera can read.
      const qr = screen.getByRole('img', { name: 'QR code of the nostrconnect code' });
      const { size, data } = encode('nostrconnect://abc?secret=s', { ecc: 'M', border: 4 });
      expect(qr.getAttribute('viewBox')).toBe(`0 0 ${size} ${size}`);
      // The whole picture, square by square: x is the column and y the row.
      let squares = '';
      for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) if (data[y][x]) squares += `M${x} ${y}h1v1h-1z`;
      expect(qr.querySelector('path')!.getAttribute('d')).toBe(squares);
      expect(postSpy.mock.calls[0][0]).toBe('/broker/headset-signer/nostrconnect');
      expect(postSpy.mock.calls[0][1]).toEqual({
        device_pubkey: DEVICE,
        relays: ['wss://relay.example'],
        device_code: 'K7QM2XWP',
      });

      getDataSpy.mockImplementation(async (path: string) =>
        path === '/broker/headset-signer/nostrconnect/p1'
          ? { state: 'paired', pairing_id: 'p1', pairing: pairingRow }
          : { pairings: [pairingRow] },
      );
      await vi.advanceTimersByTimeAsync(2100);
      await screen.findByTestId('headset-code-paired');
      await screen.findByTestId('headset-pairing');
    } finally {
      vi.useRealTimers();
    }
  });

  it('shows a signer mismatch from the status route in plain words', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      postSpy.mockResolvedValue({ data: { pairing_id: 'p2', uri: 'nostrconnect://abc?secret=s' }, status: 202 });
      await open();
      fireEvent.change(screen.getByTestId('headset-device-key'), { target: { value: DEVICE } });
      fireEvent.change(screen.getByTestId('headset-device-code'), { target: { value: 'K7QM2XWP' } });
      fireEvent.change(screen.getByTestId('headset-code-relays'), { target: { value: 'wss://relay.example' } });
      fireEvent.click(screen.getByTestId('headset-code-start'));
      await screen.findByTestId('headset-code-uri');
      getDataSpy.mockResolvedValue({ state: 'failed', code: 'signer_user_mismatch', error: 'raw text' });
      await vi.advanceTimersByTimeAsync(2100);
      const failed = await screen.findByTestId('headset-code-failed');
      expect(failed.textContent).toContain('different person');
      expect(failed.textContent).not.toContain('raw text');
    } finally {
      vi.useRealTimers();
    }
  });

  it('refuses a code request without relays and does not call the server', async () => {
    await open();
    fireEvent.change(screen.getByTestId('headset-device-key'), { target: { value: DEVICE } });
    fireEvent.click(screen.getByTestId('headset-code-start'));
    const alert = await screen.findByTestId('headset-code-error');
    expect(alert.textContent).toContain('relay');
    expect(postSpy).not.toHaveBeenCalled();
  });
});
