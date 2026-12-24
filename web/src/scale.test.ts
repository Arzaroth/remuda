import { describe, expect, it } from 'vitest';
import { bandAt, bandX, niceMax } from './scale';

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
