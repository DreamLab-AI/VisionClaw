/** That a question is open in the shared room: one's own, and those of others (ADR-2282, point 7). */
import React, { useEffect } from 'react';
import { CANDIDATE_ROOM_WORDING as ROOM } from '../../types/generated/candidates';
import { useRoomStore } from '../room-presence/roomStore';
import { useCandidateStore } from './candidateStore';
import { Button, SyntheticLabel } from './controls';
import { useQuestionsInRoom } from './roomQuestions';
import { askedText, titlesOf, withWho } from './wording';

/**
 * Show the open question to the room, or take that back. It is taken back when the question is no
 * longer on the screen. A verdict changes nothing here: were it taken back then, the room could tell.
 */
export const OpenInRoom: React.FC<{ id: string }> = ({ id }) => {
  const inRoom = useRoomStore((s) => s.status === 'in');
  const shown = useRoomStore((s) => s.shownQuestion === id);
  const { showQuestion } = useRoomStore.getState();
  const others = useQuestionsInRoom().find((q) => q.id === id)?.who ?? [];
  useEffect(() => () => showQuestion(null), [id, showQuestion]);
  if (!inRoom) return null;
  return (
    <div className="my-2 rounded border border-border p-2 text-xs" data-testid="open-in-room">
      <p role="status">{shown ? ROOM.shown : ROOM['show-means']}</p>
      {others.map((who) => <p key={who} className="mt-1">{withWho(ROOM['they-same'], who)}</p>)}
      <Button className="mt-2" onClick={() => showQuestion(shown ? null : id)}>{shown ? ROOM.stop : ROOM.show}</Button>
    </div>
  );
};

/** What others show, above the list. */
export const RoomQuestions: React.FC = () => {
  const questions = useQuestionsInRoom();
  if (questions.length === 0) return null;
  return (
    <ul aria-label="Open in the room" className="mb-2 rounded border border-border p-2 text-xs">
      {questions.map(({ id, who, asked, unread }) => (
        <li key={id} className="py-1">
          {who.map((name) => <p key={name}>{withWho(ROOM['they-show'], name)}</p>)}
          {asked && (
            <p className="mt-0.5 font-medium">
              {askedText(asked.wording, asked.question, titlesOf(asked.pages))} {asked.synthetic && <SyntheticLabel />}
            </p>
          )}
          {unread && <p className="mt-0.5">{ROOM.unread}</p>}
          <Button className="mt-1" onClick={() => void useCandidateStore.getState().openQuestion(id)}>{ROOM['open-theirs']}</Button>
        </li>
      ))}
    </ul>
  );
};
