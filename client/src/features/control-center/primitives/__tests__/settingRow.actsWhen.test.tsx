/** A row says when its value does not act in the current layout mode. */
import React from 'react';
import { describe, it, expect, afterEach } from 'vitest';
import { act, cleanup, render, screen } from '@testing-library/react';
import { SettingRow } from '../SettingRow';
import { ALL_FIELDS } from '../../registry/settingsRegistry';
import { applySettingWrites } from '../../state/settingWrites';
import { ADAPTIVE_SPEED_PATH, LIN_LOG_PATH } from '../../registry/layoutModes';

const field = (key: string) => ALL_FIELDS.find((f) => f.key === key)!;
const note = (key: string) => screen.queryByTestId(`inactive-setting-${field(key).path}`)?.textContent ?? null;
const setModes = (linLog: boolean, adaptive: boolean) =>
  act(() => applySettingWrites([{ path: LIN_LOG_PATH, value: linLog }, { path: ADAPTIVE_SPEED_PATH, value: adaptive }]));

afterEach(cleanup);

describe('layout rows by mode', () => {
  it('labels the values the default mode ignores, and only those', () => {
    setModes(true, true);
    render(<>{['springK', 'repelK', 'restLength', 'damping', 'scalingRatio', 'globalSpeed'].map((k) => <SettingRow key={k} field={field(k)} groupId="layout" />)}</>);
    expect(note('repelK')).toMatch(/LinLog Mode is on/);
    expect(note('restLength')).toMatch(/LinLog Mode is on/);
    expect(note('springK')).toMatch(/used while dragging/);
    expect(note('damping')).toMatch(/Adaptive Speed is on/);
    expect(note('scalingRatio')).toBeNull();
    expect(note('globalSpeed')).toBeNull();

    setModes(false, false);
    for (const k of ['springK', 'repelK', 'restLength', 'damping']) expect(note(k)).toBeNull();
    expect(note('scalingRatio')).toMatch(/LinLog Mode is off/);
    expect(note('globalSpeed')).toMatch(/Adaptive Speed is off/);
  });

  it('leaves a labelled row usable, because its value is still stored', () => {
    setModes(true, true);
    render(<SettingRow field={field('repelK')} groupId="layout" />);
    expect(screen.getByTestId(`setting-${field('repelK').path}`)).not.toBeDisabled();
  });
});
