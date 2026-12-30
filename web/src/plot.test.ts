import { describe, expect, it } from 'vitest';
import { path, samePlot, transition, type Plot } from './plot';

const old: Plot = { dates: ['a', 'b', 'c'], points: [[0, 3], [10, 5], [20, 2]] };

describe('plot updates', () => {
  it('ignores a new object for the same reading, including missing samples', () => {
    const gap: Plot = { points: [[0, NaN]] };
    expect(samePlot(old, structuredClone(old))).toBe(true);
    expect(samePlot(gap, { points: [[0, NaN]] })).toBe(true);
    expect(samePlot(gap, { points: [[0, 0]] })).toBe(false);
    expect(samePlot(old, { ...old, dates: ['b', 'c', 'd'] })).toBe(false);
  });

  it('moves one value while keeping the other points fixed', () => {
    const next: Plot = { ...old, points: [[0, 3], [10, 1], [20, 2]] };
    expect(transition(old, next)!(0.5)).toEqual([[0, 3], [10, 3], [20, 2]]);
  });

  it('reverses an axis change from the displayed frame', () => {
    const expanded: Plot = { ...old, points: [[0, 30], [10, 50], [20, 20]] };
    const displayed = transition(old, expanded)!(0.05);
    const reverse = transition({ ...expanded, points: displayed }, old)!;
    expect(reverse(0)).toEqual(displayed);
    expect(reverse(0.5)[1]).toEqual([10, 6.125]);
    expect(reverse(1)).toEqual(old.points);
  });

  it('snaps when an outgoing date is still collapsing', () => {
    const next: Plot = { dates: ['b', 'c', 'd'], points: [[0, 5], [10, 2], [20, 8]] };
    const displayed = transition(old, next)!(0.25);
    expect(transition({ ...next, points: displayed }, next)).toBeUndefined();
  });

  it('extends the last segment when a new week arrives', () => {
    const next: Plot = { dates: ['a', 'b', 'c', 'd'], points: [...old.points, [30, 4]] };
    const at = transition(old, next)!;
    expect(at(0)).toBe(old.points);
    expect(at(0.5)).toEqual([...old.points, [25, 3]]);
    expect(at(1)).toBe(next.points);
  });

  it('slides matching dates left as the oldest day rolls out', () => {
    const next: Plot = { dates: ['b', 'c', 'd'], points: [[0, 5], [10, 2], [20, 8]] };
    const at = transition(old, next)!;
    expect(at(0.5)).toEqual([[0, 4], [5, 5], [15, 2], [20, 5]]);
    expect(at(1)).toEqual(next.points);
  });

  it('does not blend unrelated ranges or empty charts', () => {
    expect(transition(old, { ...old, dates: ['x', 'y', 'z'] })).toBeUndefined();
    expect(transition(old, { points: [] })).toBeUndefined();
    expect(transition({ points: [] }, old)).toBeUndefined();
  });

  it('keeps steps exact, flattens peaks and handles repeated coordinates', () => {
    expect(path([])).toBe('');
    expect(path([[1, 2]])).toBe('M1.00 2.00h0');
    expect(path([[0, 2], [3, 2], [3, 5]])).toBe('M0.00 2.00L3.00 2.00L3.00 5.00');
    expect(path([[0, 0], [3, 3], [6, 0]], true)).toContain('2.00 3.00,3.00 3.00C4.00 3.00');
    expect(path([[1, 0], [1, 0], [2, 1]], true)).not.toMatch(/Infinity|NaN/);
  });
});
