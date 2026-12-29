/**
 * The question whose pages are marked in the graph, and which of them the graph does not show.
 *
 * It is the one thing the panel and the graph view share. The question goes no further than the mark:
 * it is not put into the graph data, so no filter, path, count, layout or export meets it
 * (ADR-2282, point 5).
 */
import { create } from 'zustand';
import type { CandidateQuestion } from '../../types/generated/candidates';

interface MarkState {
  /** The question open in the panel, if there is one. */
  question: CandidateQuestion | null;
  /** One that somebody else shows the room (ADR-2282, point 7). It is marked while none is open here. */
  inRoom: CandidateQuestion | null;
  /** Its pages that the graph view does not draw now. Null while no graph view has said. */
  notInView: ReadonlySet<string> | null;
  /** The graphics card could not draw the mark. */
  failed: boolean;
}

export const useMarkStore = create<MarkState>(() => ({ question: null, inRoom: null, notInView: null, failed: false }));

export const markQuestion = (question: CandidateQuestion | null): void =>
  useMarkStore.setState({ question });

export const markRoomQuestion = (inRoom: CandidateQuestion | null): void =>
  useMarkStore.setState({ inRoom });
