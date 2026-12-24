import { cacheHit, dates, iso, since, sum, total, type SpendRow, type Sum } from './spend';
import { dayOf, type RequestRow } from './requests';

/** The ranges whose earlier period still fits in the 400 days the server answers for. */
export const GLANCES = [
  [7, '7 days'],
  [30, '30 days'],
  [90, '90 days'],
] as const;

/** The days a request for `range` days and the ones before it needs, with one spare for a server a time zone away. */
export const asked = (range: number) => 2 * range + 1;

/** The longest range the server answers for: how far back its request log reaches is read off its oldest entry. */
export const REACH = 400;

export type Periods = { days: string[]; now: string[]; before: string[] };

/**
 * `days` is the range, today included. Today is not over, so the change is
 * between the full days of the range and the same days one range earlier.
 */
export function periods(range: number, today: Date): Periods {
  const all = dates(since(2 * range, today), iso(today));
  const days = all.slice(range);
  return { days, now: days.slice(0, -1), before: all.slice(0, range - 1) };
}

export type Change = { by: number; unit: 'ratio' | 'points' } | { why: 'unrecorded' | 'nothing' | 'unpriced' };
export type Figure = { value: number | null; trend: (number | null)[]; change: Change };

const ratio = (now: number, before: number): Change => (before > 0 ? { by: now / before - 1, unit: 'ratio' } : { why: 'nothing' });

const points = (now: number | null, before: number | null): Change =>
  now === null || before === null ? { why: 'nothing' } : { by: (now - before) * 100, unit: 'points' };

const within = <R>(rows: R[], days: string[], day: (r: R) => string) => {
  const wanted = new Set(days);
  return rows.filter((r) => wanted.has(day(r)));
};

export type SpendFigures = { spend: Figure; tokens: Figure; cache: Figure; sum: Sum };

/** `coversFrom` is the first day TokenGauge has on record. */
export function spendFigures(rows: SpendRow[], coversFrom: string | undefined, p: Periods): SpendFigures {
  const over = (days: string[]) => sum(within(rows, days, (r) => r.date));
  const [all, now, before] = [over(p.days), over(p.now), over(p.before)];
  const recorded = p.before.length > 0 && !!coversFrom && coversFrom <= p.before[0];
  const change = (c: Change): Change => (recorded ? c : { why: 'unrecorded' });
  const perDay = new Map<string, SpendRow[]>();
  for (const r of rows) perDay.set(r.date, [...(perDay.get(r.date) ?? []), r]);
  const each = p.days.map((d) => sum(perDay.get(d) ?? []));
  return {
    sum: all,
    spend: {
      value: all.usd,
      trend: each.map((s) => s.usd),
      change: change(now.unpriced || before.unpriced ? { why: 'unpriced' } : ratio(now.usd, before.usd)),
    },
    tokens: { value: total(all.tokens), trend: each.map((s) => total(s.tokens)), change: change(ratio(total(now.tokens), total(before.tokens))) },
    cache: { value: cacheHit(all.tokens), trend: each.map((s) => cacheHit(s.tokens)), change: change(points(cacheHit(now.tokens), cacheHit(before.tokens))) },
  };
}

/**
 * The log drops its oldest entries as it grows, so it holds the whole earlier
 * period only when an entry from before it is still there.
 */
export function requestFigure(rows: RequestRow[], p: Periods): Figure {
  const count = (days: string[]) => within(rows, days, (r) => dayOf(r.at)).reduce((a, r) => a + r.requests, 0);
  const oldest = rows.reduce((a, r) => Math.min(a, r.at), Infinity);
  const recorded = p.before.length > 0 && oldest !== Infinity && dayOf(oldest) < p.before[0];
  const perDay = new Map<string, number>();
  for (const r of rows) perDay.set(dayOf(r.at), (perDay.get(dayOf(r.at)) ?? 0) + r.requests);
  return {
    value: count(p.days),
    trend: p.days.map((d) => perDay.get(d) ?? 0),
    change: recorded ? ratio(count(p.now), count(p.before)) : { why: 'unrecorded' },
  };
}

/** Why a figure is empty, unless its fall to nothing can be told as a change. */
export const emptyNote = (f: Figure, note: string) => (f.value || 'by' in f.change ? undefined : note);

export function changeText(c: Change): string {
  if ('why' in c) return { unrecorded: 'earlier days not on record', nothing: 'nothing in the earlier days', unpriced: 'some use has no price' }[c.why];
  const sign = c.by < 0 ? '−' : '+';
  if (c.unit === 'points') return Math.abs(c.by) < 0.05 ? 'no change' : `${sign}${Math.abs(c.by).toFixed(1)} points`;
  const by = Math.abs(c.by) * 100;
  if (by < 0.05) return 'no change';
  if (by >= 1000) return `${Math.round(c.by + 1)} times as much`;
  return `${sign}${by < 10 ? by.toFixed(1) : Math.round(by)}%`;
}
