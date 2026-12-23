import React from 'react';
import { describe, it, expect, afterEach, vi } from 'vitest';
import { cleanup, fireEvent, render, screen } from '@testing-library/react';
import { ANSWER_FILTER, AnswerNodes } from '../AnswerNodes';
import { exploreStore } from '../../../graph/explore/exploreStore';
import { CAMERA_FOCUS_EVENT } from '../../cameraFocus';

const answer = {
  text: '7 concepts are isolated',
  nodes: [{ id: '20', label: 'Swarm Robotics' }, { id: '11', label: 'Ledger' }],
  ids: ['20', '11', '12', '13', '14', '15', '16'],
};

afterEach(() => { cleanup(); exploreStore.clearAll(); });

describe('AnswerNodes', () => {
  it('each named concept focuses its node', () => {
    const focused = vi.fn();
    const onFocus = (e: Event) => focused((e as CustomEvent).detail);
    window.addEventListener(CAMERA_FOCUS_EVENT, onFocus);
    render(<AnswerNodes answer={answer} />);
    fireEvent.click(screen.getByRole('button', { name: 'Swarm Robotics' }));
    window.removeEventListener(CAMERA_FOCUS_EVENT, onFocus);
    expect(focused).toHaveBeenCalledWith({ nodeId: '20' });
    expect(screen.getByText('and 5 more')).toBeInTheDocument();
  });

  it('offers every flagged id as an Explore filter that can be undone here or in Explore', () => {
    render(<AnswerNodes answer={answer} />);
    fireEvent.click(screen.getByRole('button', { name: 'Show only these 7' }));
    expect(exploreStore.getClause(ANSWER_FILTER)).toEqual({ kind: 'ids', ids: new Set(answer.ids), mode: 'include' });
    expect(exploreStore.activeCount()).toBe(1);

    fireEvent.click(screen.getByRole('button', { name: 'Show every concept again' }));
    expect(exploreStore.getClause(ANSWER_FILTER)).toBeUndefined();
  });
});
