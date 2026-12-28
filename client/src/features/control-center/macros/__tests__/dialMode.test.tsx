/** The layout dials' tooltips name the layout mode in force (ADR-2189 §4). */
import React from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, cleanup, render, screen } from '@testing-library/react';
import { MacroBar } from '../MacroBar';
import { applySettingWrites } from '../../state/settingWrites';
import { autoSaveManager } from '../../../../store/autoSaveManager';

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

const tooltip = (id: string) => screen.getByTestId(`macro-${id}`).getAttribute('title');

describe('the dials', () => {
  it('that move the layout say which layout mode is on, and follow it', () => {
    vi.spyOn(autoSaveManager, 'queueChange').mockImplementation(() => {});
    render(<MacroBar />);
    const mode = (value: string) => act(() => { applySettingWrites([{ path: 'visualisation.graphs.knowledge.physics.layoutMode', value }]); });
    mode('radial');
    for (const id of ['density', 'motion']) expect(tooltip(id)).toContain('Layout mode: Radial');
    mode('forceDirected');
    expect(tooltip('density')).toContain('Layout mode: Force directed');
    expect(tooltip('atmosphere')).not.toContain('Layout mode');
  });
});
