// Loads, creates and removes the signed-in human's headset signer pairings
// (power-user gated, like the inbox):
// `GET|POST /api/broker/headset-signer/pairings` and
// `DELETE /api/broker/headset-signer/pairings/{device_pubkey}`.
// Same client, error shape and fail-soft logging as `useBrokerCaseQueue`.

import { useCallback, useEffect, useState } from 'react';
import { unifiedApiClient } from '../../../services/api/UnifiedApiClient';
import type { ApiError } from '../../../services/api/UnifiedApiClient';
import { createLogger } from '../../../utils/loggerConfig';
import {
  headsetSignerErrorMessage,
  parseErrorCode,
  parseHeadsetPairing,
  parseHeadsetPairings,
  validatePairingInput,
  type HeadsetPairing,
} from './headsetSigner';

const logger = createLogger('headsetSigner');

const PAIRINGS_PATH = '/broker/headset-signer/pairings';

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
  pair: (deviceKey: string, bunkerUri: string) => Promise<HeadsetSignerResult>;
  unpair: (devicePubkey: string) => Promise<HeadsetSignerResult>;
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
    async (deviceKey: string, bunkerUri: string): Promise<HeadsetSignerResult> => {
      const checked = validatePairingInput(deviceKey, bunkerUri);
      if (!checked.ok) return { ok: false, error: checked.message };
      setPairing(true);
      try {
        const resp = await unifiedApiClient.post(
          PAIRINGS_PATH,
          { device_pubkey: checked.devicePubkey, bunker_uri: checked.bunkerUri },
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

  return { pairings, loading, loadError, pairing, refresh, pair, unpair };
}
