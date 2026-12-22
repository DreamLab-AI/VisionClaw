// Loads, creates and removes the signed-in human's headset signer pairings
// (power-user gated, like the inbox):
// `GET|POST /api/broker/headset-signer/pairings` and
// `DELETE /api/broker/headset-signer/pairings/{device_pubkey}`.
// Same client, error shape and fail-soft logging as `useBrokerCaseQueue`.

import { useCallback, useEffect, useRef, useState } from 'react';
import { unifiedApiClient } from '../../../services/api/UnifiedApiClient';
import type { ApiError } from '../../../services/api/UnifiedApiClient';
import { createLogger } from '../../../utils/loggerConfig';
import {
  headsetSignerErrorMessage,
  parseErrorCode,
  parseHeadsetPairing,
  parseHeadsetPairings,
  isFinalNostrConnectStatus,
  parseNostrConnectOffer,
  parseNostrConnectStatus,
  validateNostrConnectInput,
  validatePairingInput,
  type HeadsetPairing,
  type NostrConnectOffer,
  type NostrConnectStatus,
} from './headsetSigner';

const logger = createLogger('headsetSigner');

const PAIRINGS_PATH = '/broker/headset-signer/pairings';
const NOSTRCONNECT_PATH = '/broker/headset-signer/nostrconnect';

/** How often the status of a pairing by code is read. */
const CODE_POLL_MS = 2_000;

/** A pairing by code in progress: the code to scan and what the server says so far. */
export interface CodePairing {
  offer: NostrConnectOffer;
  status: NostrConnectStatus;
}

/** The server answers a pairing within 110 s (two 50 s signer waits), so the request must outlast that. */
const PAIR_TIMEOUT_MS = 115_000;

/** The outcome of a pair or unpair, with a sentence for the human when it failed. */
export interface HeadsetSignerResult {
  ok: boolean;
  error?: string;
}

export interface HeadsetSigner {
  pairings: HeadsetPairing[];
  loading: boolean;
  /** Set when the list could not be loaded. */
  loadError?: string;
  /** True while a pair request is waiting on the human's signer. */
  pairing: boolean;
  refresh: () => Promise<void>;
  pair: (deviceKey: string, bunkerUri: string, deviceCode: string) => Promise<HeadsetSignerResult>;
  unpair: (devicePubkey: string) => Promise<HeadsetSignerResult>;
  /** The pairing by code in progress or just finished, if any. */
  codePairing: CodePairing | null;
  /** Ask the server for a `nostrconnect://` code and start polling its status. */
  startCode: (deviceKey: string, relaysText: string, deviceCode: string) => Promise<HeadsetSignerResult>;
  /** Stop watching the current code and clear it. */
  cancelCode: () => void;
}

function failure(error: unknown, fallback: string): string {
  const apiError = error as Partial<ApiError> | null;
  if (apiError?.isApiError) {
    return headsetSignerErrorMessage(parseErrorCode(apiError.data), apiError.message ?? fallback);
  }
  return fallback;
}

export function useHeadsetSigner(): HeadsetSigner {
  const [pairings, setPairings] = useState<HeadsetPairing[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | undefined>(undefined);
  const [pairing, setPairing] = useState(false);
  const [codePairing, setCodePairing] = useState<CodePairing | null>(null);
  const pollTimer = useRef<ReturnType<typeof setTimeout> | null>(null);
  /** Bumped to cancel a poll loop that is still running. */
  const pollGeneration = useRef(0);

  const stopPolling = useCallback(() => {
    pollGeneration.current += 1;
    if (pollTimer.current) clearTimeout(pollTimer.current);
    pollTimer.current = null;
  }, []);

  useEffect(() => stopPolling, [stopPolling]);

  const refresh = useCallback(async () => {
    try {
      const resp = await unifiedApiClient.getData<unknown>(PAIRINGS_PATH);
      setPairings(parseHeadsetPairings(resp));
      setLoadError(undefined);
    } catch (error) {
      logger.debug('headset signer pairings fetch failed:', error);
      setLoadError('Your paired headsets could not be loaded.');
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    refresh();
  }, [refresh]);

  const pair = useCallback(
    async (deviceKey: string, bunkerUri: string, deviceCode: string): Promise<HeadsetSignerResult> => {
      const checked = validatePairingInput(deviceKey, bunkerUri, deviceCode);
      if (!checked.ok) return { ok: false, error: checked.message };
      setPairing(true);
      try {
        const resp = await unifiedApiClient.post(
          PAIRINGS_PATH,
          { device_pubkey: checked.devicePubkey, bunker_uri: checked.bunkerUri, device_code: checked.deviceCode },
          // A pair is not safe to repeat blindly, and the signer may take a minute.
          { timeout: PAIR_TIMEOUT_MS, retries: 0 },
        );
        const created = parseHeadsetPairing(resp.data);
        if (created) {
          setPairings((prev) => [...prev.filter((p) => p.devicePubkey !== created.devicePubkey), created]);
        } else {
          await refresh();
        }
        return { ok: true };
      } catch (error) {
        logger.error('headset pairing failed:', error);
        return { ok: false, error: failure(error, 'The headset could not be paired.') };
      } finally {
        setPairing(false);
      }
    },
    [refresh],
  );

  const unpair = useCallback(async (devicePubkey: string): Promise<HeadsetSignerResult> => {
    try {
      await unifiedApiClient.delete(`${PAIRINGS_PATH}/${encodeURIComponent(devicePubkey)}`);
      setPairings((prev) => prev.filter((p) => p.devicePubkey !== devicePubkey));
      return { ok: true };
    } catch (error) {
      logger.error('headset unpairing failed:', error);
      const apiError = error as Partial<ApiError> | null;
      if (apiError?.isApiError && parseErrorCode(apiError.data) === 'pairing_not_found') {
        // Already gone on the server: the list is what was wrong.
        setPairings((prev) => prev.filter((p) => p.devicePubkey !== devicePubkey));
      }
      return { ok: false, error: failure(error, 'The headset could not be unpaired.') };
    }
  }, []);

  const watchCode = useCallback(
    (offer: NostrConnectOffer) => {
      const generation = pollGeneration.current;
      const tick = async () => {
        try {
          const raw = await unifiedApiClient.getData<unknown>(
            `${NOSTRCONNECT_PATH}/${encodeURIComponent(offer.pairingId)}`,
          );
          if (generation !== pollGeneration.current) return;
          const status = parseNostrConnectStatus(raw);
          if (status) {
            setCodePairing({ offer, status });
            if (isFinalNostrConnectStatus(status)) {
              if (status.state === 'paired') await refresh();
              return;
            }
          }
        } catch (error) {
          if (generation !== pollGeneration.current) return;
          logger.debug('nostrconnect status fetch failed:', error);
          const apiError = error as Partial<ApiError> | null;
          if (apiError?.isApiError && parseErrorCode(apiError.data) === 'nostrconnect_pairing_not_found') {
            setCodePairing({
              offer,
              status: {
                state: 'failed',
                code: 'nostrconnect_pairing_not_found',
                error: 'That pairing code is no longer known to the server. Start again.',
              },
            });
            return;
          }
          // Any other failure is transient: keep asking until the server answers.
        }
        if (generation === pollGeneration.current) pollTimer.current = setTimeout(tick, CODE_POLL_MS);
      };
      pollTimer.current = setTimeout(tick, CODE_POLL_MS);
    },
    [refresh],
  );

  const startCode = useCallback(
    async (deviceKey: string, relaysText: string, deviceCode: string): Promise<HeadsetSignerResult> => {
      const checked = validateNostrConnectInput(deviceKey, relaysText, deviceCode);
      if (!checked.ok) return { ok: false, error: checked.message };
      stopPolling();
      setCodePairing(null);
      try {
        const resp = await unifiedApiClient.post(
          NOSTRCONNECT_PATH,
          { device_pubkey: checked.devicePubkey, relays: checked.relays, device_code: checked.deviceCode },
          { retries: 0 },
        );
        const offer = parseNostrConnectOffer(resp.data);
        if (!offer) return { ok: false, error: 'The server did not return a pairing code.' };
        setCodePairing({ offer, status: { state: 'waiting' } });
        watchCode(offer);
        return { ok: true };
      } catch (error) {
        logger.error('headset pairing code failed:', error);
        return { ok: false, error: failure(error, 'A pairing code could not be made.') };
      }
    },
    [stopPolling, watchCode],
  );

  const cancelCode = useCallback(() => {
    stopPolling();
    setCodePairing(null);
  }, [stopPolling]);

  return { pairings, loading, loadError, pairing, refresh, pair, unpair, codePairing, startCode, cancelCode };
}
