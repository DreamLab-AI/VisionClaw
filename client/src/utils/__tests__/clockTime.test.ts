import { describe, expect, it } from 'vitest';
import { clockTime } from '../clockTime';

describe('clockTime', () => {
  const now = new Date(2026, 5, 10, 0, 5).getTime();
  it('is the time alone today, and carries the date for another day', () => {
    const today = new Date(2026, 5, 10, 0, 1), yesterday = new Date(2026, 5, 9, 23, 58), lastYear = new Date(2025, 5, 10, 0, 1);
    expect(clockTime(today.getTime(), undefined, now)).toBe(today.toLocaleTimeString());
    const said = clockTime(yesterday.getTime(), undefined, now);
    expect(said).toContain(yesterday.toLocaleTimeString());
    expect(said).toMatch(/9/);
    expect(said).not.toContain('2026');
    expect(clockTime(lastYear.getTime(), undefined, now)).toContain('2025');
  });
});
