import type { Login } from './spend';

type Interval = { from: number; until: number; used: number; usd: Record<string, number> };

type Observation = { at: number; name: string; weight?: number };

export type Week = {
  plans?: Observation[];
  provider: string;
  login: string | null;
  account: string | null;
  openedAt: number;
  endsAt: number;
  open: boolean;
  missingFinal?: boolean;
  fable?: boolean;
  baseline?: number | null;
  meter?: number | null;
  missingBaseline?: boolean;
  excludedUsd?: number;
  used: number;
  usd: number;
  usdPerPercent: number | null;
  unattributedUsd: number;
  partial: boolean;
  unpriced: boolean;
  unattributedUnpriced?: boolean;
  offer?: number;
  weekOpenedAt?: number;
  continues?: boolean;
  unsplit?: boolean;
  intervals?: Interval[];
};

export type ValueAnswer = { weeks?: Week[]; logins?: Record<string, Login>; matchedUntil?: number | null; unavailable?: string };

export type Plan = { provider: string; login: string; account: string | null; weeks: Week[] };

export function mixed(w: Week): boolean {
  return (w.plans?.length ?? 0) > 1;
}

export function planLabel(p: Plan): string {
  return weekPlan(p.weeks[0]);
}

export function weekPlan(w: Week): string {
  return w.plans?.map((t) => t.name).join(' → ') || 'Plan unrecorded';
}

function samePlan(a: Week, b: Week): boolean {
  const x = a.plans?.[0];
  const y = b.plans?.[0];
  return !mixed(a) && !mixed(b) && x?.name === y?.name && x?.weight === y?.weight;
}

export const accountKey = (p: Plan | Week) => JSON.stringify([p.provider, p.login, p.account]);

export function plans(weeks: Week[], fable = false): Plan[] {
  const latest = new Map<string, Plan>();
  const out: Plan[] = [];
  for (const w of [...weeks].sort((a, b) => b.openedAt - a.openedAt)) {
    if (!w.login || !!w.fable !== fable) continue;
    const key = accountKey(w);
    const current = latest.get(key);
    if (current && samePlan(current.weeks[0], w)) {
      current.weeks.unshift(w);
    } else {
      const plan = { provider: w.provider, login: w.login, account: w.account, weeks: [w] };
      latest.set(key, plan);
      out.push(plan);
    }
  }
  return out;
}

// The meter's own reading for a week counted from a level a reset left
// behind, null for a week counted from zero.
export function metered(w: Week): number | null {
  return typeof w.baseline === 'number' && w.baseline > 0 && typeof w.meter === 'number' ? w.meter : null;
}

// Whether a percent of the week bought what it usually does: an offer's own
// weeks say nothing about a plan or a model outside it.
export const usual = (w: Week) => w.offer == null && !w.unsplit && !w.missingFinal;

// How the latest closed week's dollars per percent compare with the closed
// weeks before it (four at most): 2 is twice as much, 0.5 half. Null without
// two closed weeks with a whole, priced figure, or when an offer covered the
// latest or began or ended in it.
export function change(weeks: Week[]): number | null {
  const whole = weeks.filter((w) => !w.open && !w.partial && !w.unpriced);
  const closed = whole.filter((w) => usual(w) && w.usdPerPercent != null);
  if (closed.length < 2 || !usual(whole[whole.length - 1])) return null;
  const last = closed[closed.length - 1].usdPerPercent!;
  const before = closed.slice(-5, -1).map((w) => w.usdPerPercent!);
  const mean = before.reduce((a, b) => a + b, 0) / before.length;
  return mean > 0 ? last / mean : null;
}

const DAY = 86_400_000;
const HOUR = 3_600_000;

// Where the hours matched to a model stop while a machine stays silent,
// once that leaves a whole hour of these weeks out.
export function waiting(weeks: Week[], until: number | null | undefined, now: number): number | null {
  return until != null && weeks.some((w) => Math.min(w.endsAt, now) - until >= HOUR) ? until : null;
}

// The days a week ran when a reset closed it before its seventh. A part an
// offer cut off counts from the whole week's opening, and one that ends at the
// cut had no reset.
export function cutShort(w: Week): number | null {
  if (w.open || w.continues) return null;
  const days = (w.endsAt - (w.weekOpenedAt ?? w.openedAt)) / DAY;
  return days < 7 - 1 / 24 ? days : null;
}

export function changeText(ratio: number): string {
  if (ratio >= 1.05) return `${ratio.toFixed(1)}x the weeks before`;
  if (ratio <= 0.95) return `${Math.round((1 - ratio) * 100)}% under the weeks before`;
  return 'about the same as the weeks before';
}

export function ratedWeeks(weeks: Week[]): Week[] {
  return weeks.filter((w) =>
    usual(w) && !mixed(w) && !w.open && !w.partial && !w.unpriced && w.used > 0 &&
    !w.unattributedUnpriced && w.unattributedUsd <= w.usd / 100);
}

export function rate(weeks: Week[], last = 4): number | null {
  const closed = ratedWeeks(weeks).slice(-last);
  const used = closed.reduce((a, w) => a + w.used, 0);
  return used > 0 ? closed.reduce((a, w) => a + w.usd, 0) / used : null;
}

const dot = (a: number[], b: number[]) => a.reduce((sum, x, i) => sum + x * b[i], 0);

const against = (basis: number[][], column: number[]) =>
  basis.reduce((v, q) => {
    const along = dot(q, v);
    return v.map((x, i) => x - along * q[i]);
  }, column);

function orthonormal(columns: number[][]): number[][] {
  const basis: number[][] = [];
  for (const column of columns) {
    const v = against(basis, column);
    const length = Math.sqrt(dot(v, v));
    if (length > 1e-10 * Math.sqrt(dot(column, column))) basis.push(v.map((x) => x / length));
  }
  return basis;
}

export type ModelRate = {
  model: string;
  usd: number;
  count: number;
  /** Percentage points of the week per API dollar; `null` when the readings cannot tell. */
  perDollar: number | null;
  /** Its standard error; `null` with too few intervals to measure the scatter. */
  error: number | null;
};

const POINTS = 2;
const SPARE = 3;

function fit(weeks: Week[]): { rates: ModelRate[]; spare: number } {
  const spent = (i: Interval) => Object.values(i.usd).reduce((a, b) => a + b, 0);
  const intervals = weeks.flatMap((w, week) => (w.intervals ?? []).map((i) => ({ ...i, week }))).filter((i) => spent(i) > 0);
  const totals = intervals.map(spent);
  const average = intervals.reduce((n, i) => n + i.used, 0) / totals.reduce((a, b) => a + b, 0);
  const resolved = (usd: number) => usd * average >= POINTS * (1 - 1e-9);
  const samples = [...new Set(intervals.flatMap((i) => Object.keys(i.usd)))].map((model) => {
    const matches = intervals.filter((i) => i.usd[model] > 0);
    return { model, usd: matches.reduce((n, i) => n + i.usd[model], 0), count: matches.length };
  });
  // A column's size does not limit what it takes from the others in a fit:
  // one worth less than the readings resolve stays out, or a few cents of
  // one model would decide the rate of the model beside it.
  const fitted = samples.filter((s) => resolved(s.usd));
  const roots = totals.map(Math.sqrt);
  const points = intervals.map((i, j) => i.used / roots[j]);
  const columns = fitted.map((s) => intervals.map((i, j) => (i.usd[s.model] ?? 0) / roots[j]));
  const all = orthonormal(columns);
  const left = against(all, points);
  const spare = intervals.length - all.length;
  const scatter = spare > 0 ? dot(left, left) / spare : 0;
  const pull = intervals.map((_, j) => all.reduce((n, q) => n + q[j] * q[j], 0));
  const rates = samples
    .map((s) => {
      const index = fitted.indexOf(s);
      const none = { ...s, perDollar: null, error: null };
      if (index < 0 || s.count < 2) return none;
      const own = against(orthonormal(columns.filter((_, k) => k !== index)), columns[index]);
      const dollars = dot(own, own);
      if (!resolved(dollars)) return none;
      // Each reading is a whole percent, off by up to half a point either
      // way (a variance of 1/12), and the intervals either side share it.
      const readings = new Map<string, number>();
      own.forEach((x, j) => {
        const { week, from, until } = intervals[j];
        for (const [at, weight] of [[from, -x / roots[j]], [until, x / roots[j]]]) {
          readings.set(`${week}:${at}`, (readings.get(`${week}:${at}`) ?? 0) + weight);
        }
      });
      const rounding = [...readings.values()].reduce((n, x) => n + x * x, 0) / 12;
      // Hours of very different spend do not scatter alike, and one scatter
      // for all understates the error: each interval answers for its own miss.
      const uneven = own.reduce((n, x, j) => n + ((x * left[j]) / Math.max(1 - pull[j], 1e-9)) ** 2, 0);
      return {
        ...s,
        perDollar: Math.max(0, dot(own, points) / dollars),
        error: spare >= SPARE ? Math.sqrt(Math.max(scatter * dollars, rounding, uneven)) / dollars : null,
      };
    })
    .sort((a, b) => b.usd - a.usd);
  return { rates, spare };
}

export function modelRates(weeks: Week[]): ModelRate[] {
  return fit(weeks.filter(usual)).rates;
}

export type Drift = { model: string; earlier: { week: Week; perDollar: number }; later: { week: Week; perDollar: number } };

const STEADY = 8;
const APART = 4;
const WIDE = 1.25;

// A model rated in one week alone, then in another: when the two rates sit
// further apart than their errors allow, the weeks were not on one scale,
// and a model rated in one does not compare with a model rated in the other.
// The widest such pair, or null.
export function drift(weeks: Week[]): Drift | null {
  const seen = weeks.filter(usual).flatMap((week) => {
    const { rates, spare } = fit([week]);
    if (spare < STEADY) return [];
    return rates.flatMap((r) => (r.perDollar != null && r.error != null ? [{ week, model: r.model, perDollar: r.perDollar, error: r.error }] : []));
  });
  let found: Drift | null = null;
  let widest = APART;
  for (const low of seen) {
    for (const high of seen) {
      if (low.model !== high.model || high.perDollar < WIDE * low.perDollar) continue;
      const apart = (high.perDollar - low.perDollar) / Math.hypot(low.error, high.error);
      if (apart < widest) continue;
      widest = apart;
      const [earlier, later] = low.week.openedAt < high.week.openedAt ? [low, high] : [high, low];
      found = { model: low.model, earlier, later };
    }
  }
  return found;
}

export type Weight = { advertised: number; measured: number };

export function weights(ps: Plan[], advertised: Record<string, Record<string, number>>): Map<Plan, Weight> {
  const out = new Map<Plan, Weight>();
  for (const [provider, given] of Object.entries(advertised)) {
    const top = Math.max(0, ...Object.values(given));
    if (top <= 0) continue;
    const seen = new Set<string>();
    const rated = ps
      .filter((p) => !p.weeks[0]?.fable && p.provider === provider && !seen.has(p.login) && seen.add(p.login))
      .filter((p) => {
        const observed = p.weeks[0].plans?.[0]?.weight;
        return observed == null || observed === given[p.login];
      })
      .map((p) => ({ plan: p, weight: given[p.login], rate: rate(p.weeks) }))
      .filter((r): r is { plan: Plan; weight: number; rate: number } => r.weight > 0 && r.rate !== null && r.rate > 0);
    const ref = rated.find((r) => r.weight === top);
    if (rated.length < 2 || !ref) continue;
    for (const r of rated) out.set(r.plan, { advertised: r.weight / top, measured: r.rate / ref.rate });
  }
  return out;
}

export type Order = 'recent' | 'value' | 'name';

export type Filters = {
  months: number;
  minUsed: number;
  removed: boolean;
  unclaimed: boolean;
  open: boolean;
  incomplete: boolean;
  idle: boolean;
  cut: boolean;
  order: Order;
};

export const FILTERS: Filters = {
  months: 0,
  minUsed: 0,
  removed: true,
  unclaimed: false,
  open: false,
  incomplete: false,
  idle: false,
  cut: false,
  order: 'recent',
};

export function changed(f: Filters): number {
  return (Object.keys(FILTERS) as (keyof Filters)[]).filter((k) => k !== 'order' && f[k] !== FILTERS[k]).length;
}

export function removed(p: Plan, logins: Record<string, Login> | undefined): boolean {
  if (!logins) return false;
  if (!p.account) return !Object.values(logins).some((l) => !l.removed && l.provider === p.provider && l.name === p.login);
  const l = logins[p.account];
  return !l || !!l.removed;
}

export function kept(w: Week, f: Filters, now: number): boolean {
  if (f.months > 0) {
    const since = new Date(now);
    const day = since.getDate();
    since.setDate(1);
    since.setMonth(since.getMonth() - f.months);
    since.setDate(Math.min(day, new Date(since.getFullYear(), since.getMonth() + 1, 0).getDate()));
    if (w.endsAt <= since.getTime()) return false;
  }
  if (w.used < f.minUsed) return false;
  if (f.unclaimed && w.unattributedUsd >= 0.01) return false;
  if (f.open && w.open) return false;
  if (f.incomplete && (w.missingFinal || w.unsplit || mixed(w) || w.partial || w.unpriced || w.missingBaseline)) return false;
  if (f.idle && w.usd < 0.01) return false;
  if (f.cut && cutShort(w) != null) return false;
  return true;
}

type Period = { plan: Plan; weeks: Week[] };
export type Shown = Period & { periods: Period[]; hidden: number };

// The logins with a week left after the filters, in the order asked, and
// those left with none or hidden as removed, so the page can name them.
export function arrange(
  ps: Plan[],
  f: Filters,
  logins: Record<string, Login> | undefined,
  now: number,
): { shown: Shown[]; empty: Plan[]; gone: Plan[] } {
  const accounts = new Map<string, Plan[]>();
  for (const p of ps) {
    const key = accountKey(p);
    const runs = accounts.get(key) ?? [];
    runs.push(p);
    accounts.set(key, runs);
  }
  const gone: Plan[] = [];
  const empty: Plan[] = [];
  const shown: Shown[] = [];
  for (const runs of accounts.values()) {
    const latest = runs[0];
    if (f.removed && removed(latest, logins)) {
      gone.push(latest);
      continue;
    }
    const periods = runs.map((plan) => ({ plan, weeks: plan.weeks.filter((w) => kept(w, f, now)) }))
      .filter((period) => period.weeks.length);
    if (!periods.length) {
      empty.push(latest);
      continue;
    }
    const weeks = [...periods].reverse().flatMap((period) => period.weeks);
    const hidden = runs.reduce((n, p) => n + p.weeks.length, 0) - weeks.length;
    shown.push({ plan: periods[0].plan, periods, weeks, hidden });
  }
  if (f.order === 'recent') shown.sort((a, b) => b.weeks[b.weeks.length - 1].openedAt - a.weeks[a.weeks.length - 1].openedAt);
  if (f.order === 'name') shown.sort((a, b) => a.plan.login.localeCompare(b.plan.login) || a.plan.provider.localeCompare(b.plan.provider));
  if (f.order === 'value') {
    const per = new Map(shown.map((s) => [s, rate(s.weeks, s.weeks.length)]));
    shown.sort((a, b) => (per.get(b) ?? -1) - (per.get(a) ?? -1));
  }
  return { shown, empty, gone };
}
