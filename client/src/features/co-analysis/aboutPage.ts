/**
 * The questions about the page that is selected in the graph (ADR-2282, point 9).
 *
 * They are picked here, out of the list that this client has read already, and stay in the order of the
 * server. Selecting a page, counting its questions and narrowing the list to them send nothing, to the
 * server or a shared room. Opening one and reading on send what they always do, so the server sees which
 * questions are opened, and could notice that they share a page. The number is of questions that the
 * person can go through by hand, so it says nothing new, and says "so far" while the server has more.
 */
import { useEffect, useMemo } from 'react';
import { markedPages } from './candidateMarkLayout';
import { useCandidateStore } from './candidateStore';
import type { ListEntry } from './readReply';
import { aboutText } from './wording';

/** What the graph says of the node that is chosen (`useGraphSelection.ts`), as far as it matters here. */
type SelectedNode = {
  nodeId?: string;
  /** The number the same page had until now. */
  previousNodeId?: string;
  metadataId?: string;
  /** A filter hides the node just now. It stays selected. */
  notShown?: boolean;
  metadata?: { node_type?: unknown };
} | null;

/** Follows which page is selected. Mount once. */
export function useSelectedPage(): void {
  useEffect(() => {
    /** The number of the node chosen last, if it is one of the graph. */
    let chosen: string | undefined;
    const take = (node: SelectedNode): void => {
      chosen = node?.nodeId;
      useCandidateStore.getState().selectPage(node?.metadataId || null);
    };
    const onSelected = (event: Event): void => {
      const node = (event as CustomEvent<SelectedNode>).detail;
      // An agent's marker is announced in the same way, and is no page.
      take(node?.metadata?.node_type === 'agent' ? null : node);
    };
    const onUpdated = (event: Event): void => {
      const node = (event as CustomEvent<SelectedNode>).detail;
      if (!node || node.notShown || chosen === undefined || (node.previousNodeId ?? node.nodeId) !== chosen) return;
      take(node);
    };
    window.addEventListener('visionclaw:node-selected', onSelected);
    window.addEventListener('visionclaw:node-updated', onUpdated);
    return () => {
      window.removeEventListener('visionclaw:node-selected', onSelected);
      window.removeEventListener('visionclaw:node-updated', onUpdated);
      useCandidateStore.getState().selectPage(null);
    };
  }, []);
}

/** Those that name `page`, in their order. One that this client cannot read names nothing it knows of. */
export const questionsAbout = (items: readonly ListEntry[], page: string): ListEntry[] =>
  items.filter(({ item }) => item !== null && markedPages(item.question).includes(page));

export interface ShownList {
  items: readonly ListEntry[];
  /** Only those about the selected page. */
  narrowed: boolean;
  /** The words of the button for them. Null without a page selected, or without any question. */
  offer: string | null;
}

export function useShownList(): ShownList {
  const items = useCandidateStore((s) => s.items);
  const more = useCandidateStore((s) => s.more);
  const page = useCandidateStore((s) => s.page);
  const about = useCandidateStore((s) => s.about);
  return useMemo(() => {
    if (page === null || items.length === 0) return { items, narrowed: false, offer: null };
    const those = questionsAbout(items, page);
    return { items: about ? those : items, narrowed: about, offer: aboutText(those.length, more) };
  }, [items, more, page, about]);
}
