import { describe, expect, it } from 'vitest';
import { areaName } from '../groupNames';

describe('areaName', () => {
  it('sets a name in capitals, whatever the browser speaks', () => {
    expect(areaName('Robotics / Inventory mining')).toBe('ROBOTICS / INVENTORY MINING');
    expect(areaName('Größe, café')).toBe('GRÖSSE, CAFÉ');
  });
  it('keeps the letters whose capital could not be drawn', () => {
    expect(areaName('10 \u00b5m wafers')).toBe('10 \u00b5M WAFERS');
  });
});
