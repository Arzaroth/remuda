import { describe, expect, it } from 'vitest';
import { bandAt, bandX, niceMax, sparkline } from './scale';

describe('a chart scale', () => {
  it('ends on a round number at or over the largest value', () => {
    expect([0, 0.3, 1, 2.2, 7, 130, 2600].map((n) => niceMax(n))).toEqual([1, 0.5, 1, 2.5, 10, 200, 5000]);
  });

  it('keeps the top and its half whole when it counts things', () => {
    for (const n of [0, 1, 2, 3, 5, 9, 11, 21, 24, 99, 130]) {
      const top = niceMax(n, true);
      expect(top).toBeGreaterThanOrEqual(n);
      expect(top % 2).toBe(0);
    }
  });

  it('keeps the first and last bar inside the plot', () => {
    for (const n of [1, 2, 7, 90, 365]) {
      const half = (300 / n) * 0.35;
      expect(bandX(0, n, 300) - half).toBeGreaterThanOrEqual(0);
      expect(bandX(n - 1, n, 300) + half).toBeLessThanOrEqual(300);
    }
  });

  it('finds the bar under the pointer, and the nearest one outside the plot', () => {
    for (const i of [0, 3, 6]) expect(bandAt(bandX(i, 7, 300), 7, 300)).toBe(i);
    expect([bandAt(-40, 7, 300), bandAt(999, 7, 300)]).toEqual([0, 6]);
  });
});

describe('a small line', () => {
  it('starts at zero, with today apart', () => {
    expect(sparkline([0, 10, 5], 104, 24)).toEqual({ area: 'M2.0 22.0L52.0 2.0L102.0 12.0V24H2.0Z', past: 'M2.0 22.0L52.0 2.0', today: 'M52.0 2.0L102.0 12.0' });
  });

  it('leaves a gap for a day without a value, and a dot for one alone', () => {
    expect(sparkline([4, null, 4, 4, null], 104, 24)).toEqual({ area: 'M52.0 2.0L77.0 2.0V24H52.0Z', past: 'M2.0 2.0h0M52.0 2.0L77.0 2.0', today: '' });
    expect(sparkline([4, null, 4], 104, 24).today).toBe('M102.0 2.0h0');
  });

  it('closes each shaded run separately, even across a gap just before today', () => {
    expect(sparkline([0, 4, null, 2, 4], 104, 24).area).toBe('M2.0 22.0L27.0 2.0V24H2.0ZM77.0 12.0L102.0 2.0V24H77.0Z');
    expect(sparkline([4, null, 4], 104, 24).area).toBe('');
  });

  it('keeps a share that barely moves from looking like a swing', () => {
    expect(sparkline([0.9, 0.91], 104, 24, 0.2).today).toBe('M2.0 3.0L102.0 2.0');
    expect(sparkline([0, 0.01], 104, 24, 0.2).today).toBe('M2.0 22.0L102.0 21.0');
  });

  it('draws nothing out of nothing, and a flat line out of zeros', () => {
    expect(sparkline([], 104, 24)).toEqual({ area: '', past: '', today: '' });
    expect(sparkline([null, null], 104, 24)).toEqual({ area: '', past: '', today: '' });
    expect(sparkline([0, 0], 104, 24).today).toBe('M2.0 22.0L102.0 22.0');
    expect(sparkline([3], 104, 24).today).toBe('M52.0 2.0h0');
  });
});
