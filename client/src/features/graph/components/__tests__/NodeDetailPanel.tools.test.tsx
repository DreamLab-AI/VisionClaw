/** Distance, paths and pins stay folded until something is shown, then open by themselves. */
import React from 'react';
import { describe, it, expect, afterEach } from 'vitest';
import { render, screen, cleanup, act } from '@testing-library/react';
import { NodeDetailPanel } from '../NodeDetailPanel';
import { usePathStore, startPathFrom } from '../../paths/pathStore';

afterEach(() => { cleanup(); usePathStore.setState({ pathFrom: null, distances: null, path: null }); });

describe('the tools of a node', () => {
  it('open when a path is started while they are folded', () => {
    render(<NodeDetailPanel embedded />);
    act(() => { window.dispatchEvent(new CustomEvent('visionclaw:node-selected', { detail: { nodeId: '1', label: 'Plan', connections: [], metadata: {} } })); });
    const fold = screen.getByRole('button', { name: /Distance, paths and pins/ });
    expect(fold.getAttribute('aria-expanded')).toBe('false');
    act(() => startPathFrom('1'));
    expect(fold.getAttribute('aria-expanded')).toBe('true');
  });
});
