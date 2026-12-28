import { HOUR, MIN } from './format';
import type { Combined, Offer } from './types';

export type Login = {
  name: string;
  weight: number;
  used: number;
  resetsAt: number | null;
  plans?: number[];
  length: number | null;
  samples: [number, number][];
  starts?: Set<number>;
  trailed: boolean;
  seenUntil: number;
  past: Instance[];
};

export type Instance = { opened: number | null; samples: Point[] };

export type Point = [number, number];
export type Refill = { at: number; gain: number; name: string; planned?: boolean };

export function inspectionTimes(from: number, to: number, now: number, refills: Refill[]): number[] {
  const ticks = new Set([from, to]);
  for (let t = hourAfter(from); t < to; t = hourAfter(t)) ticks.add(t);
  for (const t of [now, ...refills.map((r) => r.at)]) if (t > from && t < to) ticks.add(t);
  return [...ticks].sort((a, b) => a - b);
}

export function inspectionRange(ticks: number[], now: number, selected: number | null, hover: number | null) {
  const at = hover ?? selected;
  const last = ticks.length - 1;
  const active = at !== null && at >= ticks[0] && at <= ticks[last];
  const target = active ? at : now;
  const index = ticks.findIndex((t) => t >= target);
  if (active && ticks[index] !== target) {
    const times = ticks.slice();
    times.splice(index, 0, target);
    return { times, index, active };
  }
  return { times: ticks, index: index < 0 ? last : index, active };
}

export function resetProvider(ids: string[], picked: string | undefined, preferred?: string) {
  return picked === '' ? preferred ?? ids[0] : ids.find((id) => id === picked);
}

export function localReset(value: string): string | null {
  const d = new Date(value);
  if (!Number.isFinite(d.getTime())) return null;
  const [year, month, day, hour, minute] = value.split(/[-T:]/).map(Number);
  if (d.getFullYear() !== year || d.getMonth() + 1 !== month || d.getDate() !== day || d.getHours() !== hour || d.getMinutes() !== minute) return null;
  return d.toISOString();
}

export function logins(c: Combined, now: number, written: number | null = null): Login[] {
  const top = Math.max(...c.parts.map((p) => p.weight), 0) || 1;
  const until = Math.min(now, written ?? now);
  return c.parts.map((p) => {
    const at = p.window.resetsAt ? Date.parse(p.window.resetsAt) : NaN;
    const trail = (p.window.trail ?? []).filter(([t]) => t <= until);
    return {
      name: p.name,
      weight: p.weight / top,
      used: p.window.usedPercent,
      resetsAt: Number.isFinite(at) ? at : null,
      plans: p.window.plannedResets?.filter((t) => t > now),
      length: p.window.minutes ? p.window.minutes * MIN : null,
      samples: [...trail, ...(p.window.trail && until < now ? [[until, p.window.usedPercent] as Point] : []), [now, p.window.usedPercent]],
      trailed: trail.length > 0,
      seenUntil: until,
      past: (p.window.past ?? []).map((i) => ({ opened: i.openedAt, samples: i.samples })),
    };
  });
}

export function withHistory(l: Login): Login {
  if (!l.trailed || !l.past.length) return l;
  const segments = [l.samples];
  const starts = new Set<number>();
  let before = l.samples[0][0];
  for (let i = l.past.length - 1; i >= 0; i--) {
    const earlier = l.past[i].samples.filter(([at]) => at < before);
    if (!earlier.length) continue;
    starts.add(before);
    segments.push(earlier);
    before = earlier[0][0];
  }
  return { ...l, samples: segments.reverse().flat(), starts };
}

export const capacity = (ls: Login[]) => ls.reduce((a, l) => a + l.weight * 100, 0);

export const remaining = (ls: Login[]) => ls.reduce((a, l) => a + l.weight * (100 - l.used), 0);

export const knownFrom = (ls: Login[]) => Math.max(...ls.map((l) => l.samples[0][0]));

export const offerAt = (offers: Offer[], t: number) => offers.find((o) => o.from <= t && t < o.until)?.rate ?? 1;

// The time from a to b, the stretches inside an offer weighed by its rate:
// what steady work moves the percent in proportion to.
const metered = (offers: Offer[], a: number, b: number) =>
  offers.reduce((left, o) => left - Math.max(0, Math.min(b, o.until) - Math.max(a, o.from)) * (1 - o.rate), b - a);

export function recorded(ls: Login[]): { points: Point[]; refills: Refill[] } {
  if (!ls.length) return { points: [], refills: [] };
  const start = knownFrom(ls);
  const times = [...new Set(ls.flatMap((l) => l.samples.map(([t]) => t)).filter((t) => t >= start))].sort((a, b) => a - b);
  const refills: Refill[] = [];
  const seen = ls.map(() => 0);
  const used = ls.map((l) => l.samples[0][1]);
  const points = times.map((t): Point => {
    ls.forEach((l, i) => {
      while (seen[i] + 1 < l.samples.length && l.samples[seen[i] + 1][0] <= t) {
        const [at, u] = l.samples[++seen[i]];
        if (at > start && u < used[i]) refills.push({ at, gain: l.weight * (used[i] - u), name: l.name });
        used[i] = u;
      }
    });
    return [t, ls.reduce((a, l, i) => a + l.weight * (100 - used[i]), 0)];
  });
  return { points, refills };
}

function since(ls: Login[], at: number, hours: number): number | null {
  if (!ls.length) return null;
  const from = Math.max(at - hours * HOUR, knownFrom(ls));
  return at - from < 15 * MIN ? null : from;
}

// What the login spent, at the usual rate. A rise is spread evenly over the
// work between its two readings, so a lookback or an offer can cut it.
function rise(l: Login, from: number, at: number, offers: Offer[]): number {
  let spent = 0;
  let [was, held] = l.samples[0];
  for (const [t, u] of l.samples) {
    if (t > at) break;
    if (t > from && t > was && u > held && !l.starts?.has(t)) spent += ((u - held) * (t - Math.max(from, was))) / metered(offers, was, t);
    [was, held] = [t, u];
  }
  return spent;
}

// At the rate in force at `at`, whatever part of the lookback an offer covered.
const perHour = (spent: number, from: number, at: number, offers: Offer[]) => (spent / ((at - from) / HOUR)) * offerAt(offers, at);

export function burn(ls: Login[], at: number, hours: number, offers: Offer[] = []): number | null {
  const from = since(ls, at, hours);
  if (from === null) return null;
  return perHour(ls.reduce((a, l) => a + l.weight * rise(l, from, at, offers), 0), from, at, offers);
}

export type Share = {
  name: string;
  weight: number;
  left: number;
  planned?: boolean;
  resetsAt: number | null;
  own: number | null;
  pooled: number | null;
  empty: number | null;
};

function deadline(l: Login, at: number, natural = l.resetsAt): number | null {
  const planned = l.plans?.find((t) => t > at);
  return planned !== undefined && (natural === null || planned < natural) ? planned : natural;
}

export function shares(ls: Login[], at: number, hours: number, week: Usual | null = null, offers: Offer[] = []): Share[] {
  const from = since(ls, at, hours);
  return ls.map((l, i) => {
    const slots = week?.own[i] ?? null;
    const own = week ? (slots ? (slots.reduce((a, v) => a + v, 0) / slots.length) * offerAt(offers, at) : null) : from === null ? null : perHour(rise(l, from, at, offers), from, at, offers);
    const resetsAt = deadline(l, at);
    const dry = slots
      ? emptyBy(l, at, weekly(slots, offers), at + 14 * 24 * HOUR)
      : own
        ? emptyBy(l, at, steady(own, at, offers))
        : null;
    return {
      name: l.name,
      weight: l.weight,
      left: 100 - l.used,
      resetsAt,
      ...(resetsAt !== l.resetsAt && { planned: true }),
      own,
      pooled: own === null ? null : own * l.weight,
      empty: dry !== null && (resetsAt === null || dry < resetsAt) ? dry : null,
    };
  });
}

export type Projection = {
  points: Point[];
  refills: Refill[];
  firstEmpty: { at: number; name: string } | null;
  poolEmpty: number | null;
};

// Percent per hour at a time, and when that may next change.
export type Pace = { at: (t: number) => number; until: (t: number) => number };

const boundary = (offers: Offer[], t: number) =>
  Math.min(Infinity, ...offers.flatMap((o) => [o.from, o.until]).filter((end) => end > t));

// A burn measured at `at` and kept up: the same work, at each hour's rate.
export function steady(rate: number, at: number, offers: Offer[]): Pace {
  const usual = rate / offerAt(offers, at);
  return { at: (t) => usual * offerAt(offers, t), until: (t) => boundary(offers, t) };
}

export function weekly(slots: number[], offers: Offer[]): Pace {
  return { at: rateAt(slots, offers), until: (t) => Math.min(hourAfter(t), boundary(offers, t)) };
}

export function project(ls: Login[], now: number, pace: Pace, until: number): Projection {
  const left = ls.map((l) => 100 - l.used);
  const natural = ls.map((l) => l.resetsAt);
  const next = ls.map((l) => deadline(l, now));
  const pool = () => ls.reduce((a, l, i) => a + l.weight * left[i], 0);
  const points: Point[] = [[now, pool()]];
  const refills: Refill[] = [];
  let firstEmpty: Projection['firstEmpty'] = null;
  let poolEmpty: number | null = ls.length && pool() === 0 ? now : null;
  let t = now;
  for (let guard = 0; t < until && guard < 10_000; guard++) {
    const rate = pace.at(t);
    const open = ls.map((_, i) => i).filter((i) => left[i] > 0);
    const d = open.length ? open.reduce((a, i) => ((next[i] ?? Infinity) < (next[a] ?? Infinity) ? i : a)) : null;
    if (d !== null && rate > 0 && natural[d] === null && ls[d].length) {
      natural[d] = t + ls[d].length;
      next[d] = deadline(ls[d], t, natural[d]);
    }
    const soonest = Math.max(t, Math.min(...next.map((n) => n ?? Infinity)));
    const dry = d !== null && rate > 0 ? t + ((left[d] * ls[d].weight) / rate) * HOUR : Infinity;
    const to = Math.min(dry, soonest, until, pace.until(t));
    if (d !== null && rate > 0) left[d] = Math.max(0, left[d] - (((to - t) / HOUR) * rate) / ls[d].weight);
    t = to;
    points.push([t, pool()]);
    if (d !== null && t === dry) {
      left[d] = 0;
      if (!firstEmpty) firstEmpty = { at: t, name: ls[d].name };
      if (poolEmpty === null && left.every((x) => x === 0)) poolEmpty = t;
    }
    let refilled = false;
    ls.forEach((l, i) => {
      const n = next[i];
      if (n === null || n > t) return;
      if (left[i] < 100) refills.push({ at: t, gain: l.weight * (100 - left[i]), name: l.name, ...(n !== natural[i] && { planned: true }) });
      left[i] = 100;
      natural[i] = null;
      next[i] = deadline(l, t, null);
      refilled = true;
    });
    if (refilled) points.push([t, pool()]);
  }
  return { points, refills, firstEmpty, poolEmpty };
}

const WEEK_HOURS = 168;
const FULL = 99.5;

const hourOf = (t: number) => {
  const wall = t - new Date(t).getTimezoneOffset() * MIN;
  return t - (((wall % HOUR) + HOUR) % HOUR);
};
export const hourAfter = (t: number) => {
  let next = hourOf(t + HOUR);
  while (hourOf(next) !== next) next = hourOf(next + HOUR);
  return next;
};
const hourFrom = (t: number) => (hourOf(t) === t ? t : hourAfter(t));

const slotOf = (t: number) => {
  const d = new Date(t);
  return d.getDay() * 24 + d.getHours();
};

export const rateAt = (slots: number[], offers: Offer[] = []) => (t: number) => slots[slotOf(t)] * offerAt(offers, t);

type Hourly = { rise: Map<number, number>; seen: Set<number>; full: Set<number> };

// What each hour on record spent, at the usual rate: a rise seen during an
// offer counts for what the same work moves the percent by outside it.
function hourly(l: Login, offers: Offer[]): Hourly {
  const out: Hourly = { rise: new Map(), seen: new Set(), full: new Set() };
  const lastSeen = Math.max(-Infinity, ...l.past.map((i) => i.samples.at(-1)?.[0] ?? -Infinity));
  const opened = l.resetsAt !== null && l.length ? Math.max(l.resetsAt - l.length, lastSeen) : null;
  const current = l.trailed ? [{ opened, samples: l.samples.filter(([t]) => t <= l.seenUntil) }] : [];
  for (const { opened, samples } of [...l.past, ...current]) {
    if (!samples.length) continue;
    const pts: Point[] = opened !== null && samples[0][0] > opened ? [[opened, 0], ...samples] : samples;
    for (let k = hourFrom(pts[0][0]); hourAfter(k) <= pts.at(-1)![0]; k = hourAfter(k)) out.seen.add(k);
    for (let i = 1; i < pts.length; i++) {
      const [a, was] = pts[i - 1];
      const [b, now] = pts[i];
      if (b <= a) continue;
      if (was >= FULL) for (let k = hourFrom(a); hourAfter(k) <= b; k = hourAfter(k)) out.full.add(k);
      if (now <= was) continue;
      for (let k = hourOf(a); k < b; k = hourAfter(k)) {
        const part = (Math.min(b, hourAfter(k)) - Math.max(a, k)) / metered(offers, a, b);
        out.rise.set(k, (out.rise.get(k) ?? 0) + (now - was) * part);
      }
    }
  }
  return out;
}

function average(hours: Iterable<number>, before: number, value: (k: number) => number | null): { slots: number[]; hours: number } | null {
  const sum = Array<number>(WEEK_HOURS).fill(0);
  const n = Array<number>(WEEK_HOURS).fill(0);
  for (const k of hours) {
    if (k >= before) continue;
    const v = value(k);
    if (v === null) continue;
    sum[slotOf(k)] += v;
    n[slotOf(k)]++;
  }
  const count = n.reduce((a, v) => a + v, 0);
  if (count < 24) return null;
  const all = sum.reduce((a, v) => a + v, 0) / count;
  const ofHour = (h: number) => {
    let [s, c] = [0, 0];
    for (let d = 0; d < 7; d++) [s, c] = [s + sum[d * 24 + h], c + n[d * 24 + h]];
    return c ? s / c : all;
  };
  return { slots: sum.map((v, i) => (n[i] ? v / n[i] : ofHour(i % 24))), hours: count };
}

export type Usual = { slots: number[]; days: number; week: number; own: (number[] | null)[]; unseen: string[] };

export function usual(ls: Login[], now: number, offers: Offer[] = []): Usual | null {
  if (!ls.length) return null;
  const hs = ls.map((l) => hourly(l, offers));
  const before = hourOf(now);
  const known = hs.filter((h) => h.seen.size);
  if (!known.length) return null;
  const pool = average(known[0].seen, before, (k) => {
    if (!known.every((h) => h.seen.has(k)) || known.every((h) => h.full.has(k))) return null;
    return ls.reduce((a, l, i) => a + l.weight * (hs[i].rise.get(k) ?? 0), 0);
  });
  if (!pool) return null;
  return {
    slots: pool.slots,
    days: pool.hours / 24,
    week: pool.slots.reduce((a, v) => a + v, 0),
    own: hs.map((h) => average(h.seen, before, (k) => (h.full.has(k) ? null : (h.rise.get(k) ?? 0)))?.slots ?? null),
    unseen: ls.filter((_, i) => !hs[i].seen.size).map((l) => l.name),
  };
}

function emptyBy(l: Login, at: number, pace: Pace, horizon = Infinity): number | null {
  let left = 100 - l.used;
  if (left <= 0) return at;
  const end = Math.min(horizon, deadline(l, at) ?? Infinity);
  for (let t = at; t < end; ) {
    const to = Math.min(end, pace.until(t));
    const rate = pace.at(t);
    const dry = rate > 0 ? t + (left / rate) * HOUR : Infinity;
    if (dry <= to) return Number.isFinite(dry) ? dry : null;
    left -= (rate * (to - t)) / HOUR;
    t = to;
  }
  return null;
}

export function pick(all: Combined[], title: string | undefined): Combined | null {
  if (!all.length) return null;
  const minutes = (c: Combined) => Math.max(0, ...c.parts.map((p) => p.window.minutes ?? 0));
  return all.find((c) => c.title === title) ?? all.reduce((a, b) => (minutes(b) > minutes(a) ? b : a));
}
