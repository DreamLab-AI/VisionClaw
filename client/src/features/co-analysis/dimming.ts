/**
 * Whether the rest of the graph is dimmed while one's own question is open (ADR-2282, point 5).
 *
 * Each person at this browser has their own choice. Until they make one it is dimmed, but not for
 * somebody whose system asks for less transparency or more contrast: it is a dark layer that can be
 * seen through, and it takes contrast from everything under it.
 */
import { useEffect, useState } from 'react';
import { create } from 'zustand';
import { useCandidateStore } from './candidateStore';

const KEY = 'visionclaw.co-analysis.dim.';
const NO_LAYERS = '(prefers-reduced-transparency: reduce), (prefers-contrast: more), (forced-colors: active)';

/** What people have chosen since the page was loaded. */
const useChosen = create<Record<string, boolean>>(() => ({}));

function remembered(person: string): boolean | null {
  try {
    const kept = localStorage.getItem(KEY + person);
    return kept === null ? null : kept === 'on';
  } catch { return null; }
}

function systemMinds(): MediaQueryList | null {
  return typeof window !== 'undefined' && typeof window.matchMedia === 'function' ? window.matchMedia(NO_LAYERS) : null;
}

export function useDimming(): boolean {
  const person = useCandidateStore((s) => s.person) ?? '';
  const chosen = useChosen((s) => s[person]) ?? remembered(person);
  const [minds, setMinds] = useState(() => systemMinds()?.matches ?? false);
  useEffect(() => {
    const query = systemMinds();
    const follow = (): void => setMinds(query?.matches ?? false);
    query?.addEventListener?.('change', follow);
    return () => query?.removeEventListener?.('change', follow);
  }, []);
  return chosen ?? !minds;
}

export function setDimming(on: boolean): void {
  const person = useCandidateStore.getState().person ?? '';
  useChosen.setState({ [person]: on });
  try { localStorage.setItem(KEY + person, on ? 'on' : 'off'); } catch { /* It holds until the page is closed. */ }
}
