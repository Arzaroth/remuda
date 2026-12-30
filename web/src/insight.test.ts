import { describe, expect, it } from 'vitest';
import { OTHER, area, places, ranking, sift, splitFor, stacks, toggled } from './insight';
import type { SpendRow } from './spend';

const row = (over: Partial<SpendRow>, usd = 1): SpendRow => ({
  date: '2026-12-01',
  provider: 'claude',
  model: 'a',
  login: 'l1',
  source: 'cli',
  sessions: 1,
  tokens: { i: 10, o: 5, cr: 85 },
  usd: { input: usd, output: 0, cacheWrite: 0, cacheRead: 0 },
  ...over,
});
const days = ['2026-12-01', '2026-12-02'];
const rows = [
  row({ model: 'b' }, 3),
  row({ model: 'a' }, 6),
  row({ model: 'a', date: '2026-12-02', provider: 'codex', login: null }, 2),
  row({ model: 'c', tokens: { i: 0, o: 900 } }, 1),
];

describe('stacks', () => {
  it('has a value for every day of each entry, the biggest spender first', () => {
    const s = stacks(rows, days, 'model', 'spend', places(rows, 'model'), 7);
    expect(s).toEqual([
      { id: 'a', values: [6, 2], folds: 1 },
      { id: 'b', values: [3, 0], folds: 1 },
      { id: 'c', values: [1, 0], folds: 1 },
    ]);
  });

  it('keeps the order whichever measure is drawn', () => {
    const order = places(rows, 'model');
    expect(stacks(rows, days, 'model', 'output', order, 7).map((s) => [s.id, area(s)])).toEqual([['a', 10], ['b', 5], ['c', 900]]);
  });

  it('folds what has no colour of its own into one', () => {
    const s = stacks(rows, days, 'model', 'spend', places(rows, 'model'), 1);
    expect(s.map((x) => [x.id, x.folds, area(x)])).toEqual([['a', 1, 8], [OTHER, 2, 4]]);
  });

  it('keeps places taken from every row when a filter drops some', () => {
    const order = places(rows, 'model');
    const s = stacks(rows.filter((r) => r.model !== 'a'), days, 'model', 'spend', order, 2);
    expect(s.map((x) => x.id)).toEqual(['b', OTHER]);
    expect(order.get('b')).toBe(1);
  });

  it('splits by CLI and by login, an unattributed one included', () => {
    expect(stacks(rows, days, 'cli', 'sessions', places(rows, 'cli'), 7).map((s) => [s.id, s.values])).toEqual([['claude', [3, 0]], ['codex', [0, 1]]]);
    expect(stacks(rows, days, 'login', 'tokens', places(rows, 'login'), 7).map((s) => s.id)).toEqual(['l1', '']);
  });

  it('is empty without rows, and holds one day', () => {
    expect(stacks([], days, 'model', 'spend', new Map(), 7)).toEqual([]);
    expect(stacks(rows, ['2026-12-02'], 'model', 'spend', places(rows, 'model'), 7)).toEqual([{ id: 'a', values: [2], folds: 1 }]);
  });
});

describe('hidden series', () => {
  const s = stacks(rows, days, 'model', 'spend', places(rows, 'model'), 7);

  it('leave the bars, and are counted with what they add up to', () => {
    const left = sift(s, new Set(['a', 'gone']));
    expect(left.shown.map((x) => x.id)).toEqual(['b', 'c']);
    expect([left.off, left.offValue]).toEqual([1, 8]);
  });

  it('can all be hidden, and come back one by one', () => {
    const none = new Set(['a', 'b', 'c']);
    expect(sift(s, none)).toEqual({ shown: [], off: 3, offValue: 12 });
    expect(sift(s, toggled(none, 'b')).shown.map((x) => x.id)).toEqual(['b']);
    expect(none.size).toBe(3);
    expect([...toggled(new Set(), 'a')]).toEqual(['a']);
  });
});

describe('ranking', () => {
  it('orders by the measure asked for, with shares that add up to one', () => {
    expect(ranking(rows, 'model', 'spend').map((r) => [r.id, r.share])).toEqual([['a', 8 / 12], ['b', 3 / 12], ['c', 1 / 12]]);
    const output = ranking(rows, 'model', 'output');
    expect(output[0].id).toBe('c');
    expect(output.reduce((a, r) => a + r.share!, 0)).toBeCloseTo(1);
  });

  it('has no share of nothing', () => {
    expect(ranking([], 'cli', 'spend')).toEqual([]);
    expect(ranking([row({ usd: null })], 'cli', 'spend')[0].share).toBeNull();
  });
});

it('adds sessions up per CLI alone', () => {
  expect(splitFor('sessions', 'model')).toBe('cli');
  expect(splitFor('output', 'login')).toBe('login');
});

it('groups daily totals across CLIs with the most recent date first', () => {
  const daily = ranking(rows, 'day', 'spend');
  expect(daily.map(({ id, value }) => [id, value])).toEqual([[days[1], 2], [days[0], 10]]);
  expect(daily[0].share).toBeCloseTo(2 / 12);
});
