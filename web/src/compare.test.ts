import { afterEach, describe, expect, it, vi } from 'vitest';
import { GLANCES, REACH, asked, changeText, emptyNote, periods, requestFigure, spendFigures } from './compare';
import type { RequestRow } from './requests';
import type { SpendRow } from './spend';

const row = (date: string, usd: number, over: Partial<SpendRow> = {}): SpendRow => ({
  date,
  provider: 'claude',
  model: 'a',
  login: null,
  source: 'cli',
  tokens: { i: 10, o: 10, cr: 90 },
  usd: { input: usd, output: 0, cacheWrite: 0, cacheRead: 0 },
  ...over,
});
const request = (at: string, requests: number): RequestRow => ({
  at: new Date(at).getTime(),
  provider: 'claude',
  model: 'a',
  login: null,
  key: null,
  outcome: 'ok',
  requests,
  tokens: {},
  reasoning: 0,
  latencyMs: 0,
  generatingMs: 0,
  generated: 0,
});

afterEach(() => vi.unstubAllEnvs());

describe('periods', () => {
  it('leaves today out of both sides, and compares the same weekdays', () => {
    const p = periods(7, new Date('2026-12-24T09:00:00'));
    expect([p.days[0], p.days.at(-1), p.days.length]).toEqual(['2026-12-18', '2026-12-24', 7]);
    expect([p.now[0], p.now.at(-1), p.now.length]).toEqual(['2026-12-18', '2026-12-23', 6]);
    expect([p.before[0], p.before.at(-1), p.before.length]).toEqual(['2026-12-11', '2026-12-16', 6]);
  });

  it('has nothing to compare over a single day', () => {
    const p = periods(1, new Date('2026-12-24T09:00:00'));
    expect(p).toEqual({ days: ['2026-12-24'], now: [], before: [] });
    expect(spendFigures([row('2026-12-24', 3)], '2026-01-01', p).spend).toEqual({ value: 3, trend: [3], change: { why: 'unrecorded' } });
  });

  it.each([
    ['Europe/Paris', '2026-10-25T00:30:00'],
    ['Europe/Paris', '2026-03-29T23:30:00'],
    ['America/New_York', '2026-11-01T01:30:00'],
    ['Pacific/Auckland', '2026-09-27T12:00:00'],
  ])('has every day once around the clock change in %s', (zone, at) => {
    vi.stubEnv('TZ', zone);
    for (const day of [0, 1, 2, 3]) {
      const today = new Date(at);
      today.setDate(today.getDate() + day);
      const p = periods(7, today);
      expect(new Set([...p.before, ...p.days]).size).toBe(13);
      expect([p.days.length, p.now.length, p.before.length]).toEqual([7, 6, 6]);
    }
  });

  it('puts a request on the viewer\'s own day', () => {
    vi.stubEnv('TZ', 'Asia/Tokyo');
    const p = periods(7, new Date('2026-12-24T03:00:00Z'));
    const f = requestFigure([request('2026-12-23T15:30:00Z', 2), request('2026-12-23T14:30:00Z', 5)], p);
    expect(f.trend.slice(-2)).toEqual([5, 2]);
  });

  it('never asks the server for more than it answers', () => {
    for (const [range] of GLANCES) expect(asked(range)).toBeLessThanOrEqual(REACH);
  });
});

describe('the spend figures', () => {
  const p = periods(7, new Date('2026-12-24T09:00:00'));
  const rows = [row('2026-12-24', 50), row('2026-12-20', 6), row('2026-12-12', 4), row('2026-12-17', 99)];

  it('count today but compare full days', () => {
    const f = spendFigures(rows, '2026-12-11', p);
    expect(f.spend.value).toBe(56);
    expect(f.spend.trend).toEqual([0, 0, 6, 0, 0, 0, 50]);
    expect(f.spend.change).toEqual({ by: 0.5, unit: 'ratio' });
  });

  it.each(['2026-12-12', undefined])('claim no change when the record starts at %s', (from) => {
    const f = spendFigures(rows, from, p);
    expect([f.spend.change, f.tokens.change, f.cache.change]).toEqual(Array(3).fill({ why: 'unrecorded' }));
    expect(f.spend.value).toBe(56);
  });

  it('claim none against an earlier period without use', () => {
    const f = spendFigures(rows.slice(0, 2), '2026-01-01', p);
    expect([f.spend.change, f.tokens.change, f.cache.change]).toEqual(Array(3).fill({ why: 'nothing' }));
  });

  it('tell a fall to nothing as a change, and say why only without one', () => {
    const p7 = periods(7, new Date('2026-12-24T12:00:00'));
    const fell = spendFigures([row('2026-12-12', 4)], '2026-01-01', p7);
    expect([fell.spend.value, fell.spend.change]).toEqual([0, { by: -1, unit: 'ratio' }]);
    expect([emptyNote(fell.spend, 'no use'), emptyNote(fell.cache, 'no use')]).toEqual([undefined, 'no use']);
    expect(emptyNote(spendFigures([], '2026-01-01', p7).spend, 'no use')).toBe('no use');
  });

  it('claim none on the cost when either side has a row without a price', () => {
    const f = spendFigures([...rows, row('2026-12-13', 0, { usd: null })], '2026-01-01', p);
    expect(f.spend.change).toEqual({ why: 'unpriced' });
    expect(f.tokens.change).toHaveProperty('by');
  });

  it('compare the cache share in points, over the period and not day by day', () => {
    const cache = [row('2026-12-20', 1, { tokens: { i: 20, cr: 80 } }), row('2026-12-12', 1, { tokens: { i: 25, cr: 75, o: 400 } })];
    const f = spendFigures(cache, '2026-01-01', p);
    expect(f.cache.value).toBeCloseTo(0.8);
    expect(f.cache.trend).toEqual([null, null, 0.8, null, null, null, null]);
    expect(changeText(f.cache.change)).toBe('+5.0 points');
  });

  it('are zero, with no share, without rows', () => {
    const f = spendFigures([], undefined, p);
    expect([f.spend.value, f.tokens.value, f.cache.value]).toEqual([0, 0, null]);
  });
});

describe('the proxy requests', () => {
  const p = periods(7, new Date('2026-12-24T09:00:00'));
  const recent = [request('2026-12-24T08:00:00', 9), request('2026-12-19T08:00:00', 3), request('2026-12-13T08:00:00', 4)];

  it('compare once the log is seen to reach past the earlier period', () => {
    const f = requestFigure([...recent, request('2026-12-10T23:00:00', 70)], p);
    expect(f.value).toBe(12);
    expect(f.change).toEqual({ by: -0.25, unit: 'ratio' });
  });

  it('claim no change when the log may have lost its start', () => {
    expect(requestFigure(recent, p).change).toEqual({ why: 'unrecorded' });
    expect(requestFigure([...recent, request('2026-12-11T00:00:00', 1)], p).change).toEqual({ why: 'unrecorded' });
    expect(requestFigure([], p)).toEqual({ value: 0, trend: Array(7).fill(0), change: { why: 'unrecorded' } });
  });
});

it('writes a change short', () => {
  const text = (by: number, unit: 'ratio' | 'points' = 'ratio') => changeText({ by, unit });
  expect([text(0.123), text(-0.0412), text(0.0002), text(20), text(-3.21, 'points'), text(0.01, 'points')]).toEqual([
    '+12%', '−4.1%', 'no change', '21 times as much', '−3.2 points', 'no change',
  ]);
});
