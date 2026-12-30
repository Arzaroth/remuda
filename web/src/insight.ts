import { by, daily, total, usdOf, split, type SpendRow, type Sum } from './spend';

export const MEASURES = [
  ['spend', 'Spend'],
  ['tokens', 'Tokens'],
  ['output', 'Output tokens'],
  ['sessions', 'Sessions'],
] as const;
export type Measure = (typeof MEASURES)[number][0];

export const SPLITS = [
  ['model', 'Model'],
  ['cli', 'CLI'],
  ['login', 'Login'],
] as const;
export type SplitBy = (typeof SPLITS)[number][0];

/** The id of the series that adds up everything past the last colour. */
export const OTHER = '*other';

export type Breakdown = SplitBy | 'day';

export const keyOf: Record<Breakdown, (r: SpendRow) => string> = {
  day: (r) => r.date,
  model: (r) => r.model,
  cli: (r) => r.provider,
  login: (r) => r.login ?? '',
};

export const ofRow: Record<Measure, (r: SpendRow) => number> = {
  spend: usdOf,
  tokens: (r) => total(split(r.tokens)),
  output: (r) => r.tokens.o ?? 0,
  sessions: (r) => r.sessions ?? 0,
};

export const measured: Record<Measure, (s: Sum) => number> = {
  spend: (s) => s.usd,
  tokens: (s) => total(s.tokens),
  output: (s) => s.tokens.output,
  sessions: (s) => s.sessions,
};

// The export does not say whether a session that used two models or two logins
// counts once or on each, so sessions are only added up per CLI.
export const splitFor = (measure: Measure, wanted: SplitBy): SplitBy => (measure === 'sessions' ? 'cli' : wanted);

/**
 * Where each entry of a split stands, by its spend over the whole range. The
 * place gives the colour, so neither a filter, a measure nor a hidden series
 * repaints one.
 */
export function places(rows: SpendRow[], splitBy: Breakdown): Map<string, number> {
  return new Map(by(rows, keyOf[splitBy]).map(([id], i) => [id, i]));
}

export type Stack = { id: string; values: number[]; folds: number };

/** One stack per entry with a colour of its own, in the order of `places`, the rest folded into the last. */
export function stacks(
  rows: SpendRow[],
  days: string[],
  splitBy: SplitBy,
  measure: Measure,
  order: Map<string, number>,
  colours: number,
): Stack[] {
  const at = (id: string) => order.get(id) ?? Infinity;
  const per = [...daily(rows, days, keyOf[splitBy], ofRow[measure])].sort((a, b) => at(a[0]) - at(b[0]));
  const own = per.filter(([id]) => at(id) < colours).map(([id, values]) => ({ id, values, folds: 1 }));
  const rest = per.filter(([id]) => at(id) >= colours);
  if (!rest.length) return own;
  const values = days.map((_, i) => rest.reduce((a, [, v]) => a + v[i], 0));
  return [...own, { id: OTHER, values, folds: rest.length }];
}

export const area = (s: { values: number[] }) => s.values.reduce((a, v) => a + v, 0);

/** The series left on the chart, how many are off it and what those add up to. */
export function sift<S extends { id: string; values: number[] }>(series: S[], hidden: ReadonlySet<string>) {
  const off = series.filter((s) => hidden.has(s.id));
  return { shown: series.filter((s) => !hidden.has(s.id)), off: off.length, offValue: off.reduce((a, s) => a + area(s), 0) };
}

export function toggled(hidden: ReadonlySet<string>, id: string): Set<string> {
  const next = new Set(hidden);
  if (!next.delete(id)) next.add(id);
  return next;
}

export type Ranked = { id: string; sum: Sum; value: number; share: number | null };

/** Each entry of a split with its share of the measure, the largest first. */
export function ranking(rows: SpendRow[], splitBy: Breakdown, measure: Measure): Ranked[] {
  const all = by(rows, keyOf[splitBy]).map(([id, sum]) => ({ id, sum, value: measured[measure](sum) }));
  const whole = all.reduce((a, e) => a + e.value, 0);
  return all.sort((a, b) => splitBy === 'day' ? b.id.localeCompare(a.id) : b.value - a.value).map((e) => ({ ...e, share: whole > 0 ? e.value / whole : null }));
}
