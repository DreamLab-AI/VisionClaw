import React from 'react';
import { describe, it, expect, vi } from 'vitest';
import { render, screen, fireEvent } from '@testing-library/react';
import { SettingSlider } from '../SettingSlider';
import { physicsSlider } from '../../registry/physicsSettings';

const spring = physicsSlider({ key: 'springK', label: 'Spring strength' });
const setup = (value: number, onChange = vi.fn()) => {
  render(<SettingSlider field={spring} testId="s" value={value} onChange={onChange} />);
  return { onChange, number: screen.getByTestId('s-readout') as HTMLInputElement, slider: screen.getByTestId('s') as HTMLInputElement };
};
const type = (el: HTMLInputElement, text: string, key = 'Enter') => {
  fireEvent.change(el, { target: { value: text } });
  fireEvent.keyDown(el, { key });
};

describe('the number beside a slider', () => {
  it('takes a value beyond the slider, up to what the server stores', () => {
    const { onChange, number, slider } = setup(12);
    expect(Number(slider.max)).toBe(100);
    type(number, '300');
    expect(onChange).toHaveBeenLastCalledWith(300);
    type(number, '9000');
    expect(onChange).toHaveBeenLastCalledWith(500);
    type(number, '12,5');
    expect(onChange).toHaveBeenLastCalledWith(12.5);
  });

  it('shows a stored value from beyond the slider as it is and writes nothing by itself', () => {
    const { onChange, number } = setup(300);
    expect(Number(number.value)).toBe(300);
    fireEvent.focus(number);
    fireEvent.blur(number);
    expect(onChange).not.toHaveBeenCalled();
  });

  it('is not rounded to the slider\'s step', () => {
    const rest = physicsSlider({ key: 'restLength', label: 'Rest length' });
    render(<SettingSlider field={rest} testId="r" value={62.4} onChange={vi.fn()} />);
    expect((screen.getByTestId('r-readout') as HTMLInputElement).value).toBe('62.4');
  });

  it('drops what is not a number, an empty field and an escaped edit', () => {
    const { onChange, number } = setup(12);
    for (const [text, key] of [['abc', 'Enter'], ['', 'Enter'], ['44', 'Escape']]) type(number, text, key);
    fireEvent.blur(number);
    expect(onChange).not.toHaveBeenCalled();
    expect(Number(number.value)).toBe(12);
  });
});
