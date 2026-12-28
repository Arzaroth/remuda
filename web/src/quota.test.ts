import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';
import { HOUR, MIN } from './format';
import { burn, capacity, hourAfter, inspectionRange, inspectionTimes, knownFrom, localReset, logins, pick, project, rateAt, recorded, remaining, resetProvider, shares, steady, usual, weekly, withHistory, type Login, type Point } from './quota';
import type { Combined, Window } from './types';

const NOW = Date.UTC(2026, 10, 4, 12);
const WEEK = 7 * 24 * HOUR;

const login = (name: string, used: number, resetsIn: number | null, samples: [number, number][] = [], weight = 1): Login => ({
  name,
  weight,
  used,
  resetsAt: resetsIn === null ? null : NOW + resetsIn,
  length: WEEK,
  samples: [...samples, [NOW, used]],
  trailed: samples.length > 0,
  seenUntil: NOW,
  past: [],
});

const win = (used: number, resetsAt: string | null, trail: [number, number][] = [], minutes = 10080): Window => ({
  title: 'Weekly',
  minutes,
  usedPercent: used,
  resetsAt,
  trail,
});

const combined = (title: string, parts: [string, Window, number][]): Combined => ({
  title,
  weighted: true,
  used: 0,
  of: 0,
  pooled: 0,
  parts: parts.map(([name, window, weight]) => ({ name, active: false, window, weight })),
  widths: [],
  leftOut: [],
});

it('steps through the visible hours, now and exact resets only once, in order', () => {
  const start = hourAfter(NOW);
  const end = start + 3 * HOUR;
  const now = start + 17 * MIN;
  const reset = end - 5 * MIN;
  const refills = [end, reset, start + HOUR, reset, now, end + MIN, start - MIN]
    .map((at) => ({ at, gain: 50, name: 'work' }));
  expect(inspectionTimes(start, end, now, refills)).toEqual([
    start, now, start + HOUR, start + 2 * HOUR, reset, end,
  ]);
  expect(inspectionTimes(now, start + HOUR, end, [])).toEqual([now, start + HOUR]);
});

it('steps from a pointer reading to the nearest stop on either side, including refills', () => {
  const ticks = [0, HOUR, HOUR + 5 * MIN, 2 * HOUR];
  for (const [at, before, after] of [
    [30 * MIN, 0, HOUR],
    [HOUR + MIN, HOUR, HOUR + 5 * MIN],
    [HOUR + 5 * MIN, HOUR, 2 * HOUR],
  ]) {
    const { times, index } = inspectionRange(ticks, 0, HOUR, at);
    expect(times.slice(index - 1, index + 2)).toEqual([before, at, after]);
  }
});

it('restores the focused time when the pointer leaves and clears it on dismissal', () => {
  const ticks = [0, HOUR, 2 * HOUR, 3 * HOUR];
  const preview = inspectionRange(ticks, 3 * HOUR, HOUR, 90 * MIN);
  expect(preview.times[preview.index]).toBe(90 * MIN);
  const restored = inspectionRange(ticks, 3 * HOUR, HOUR, null);
  expect(restored).toEqual({ times: ticks, index: 1, active: true });
  expect(restored.times[restored.index + 1]).toBe(2 * HOUR);
  expect(inspectionRange(ticks, 4 * HOUR, null, null)).toEqual({ times: ticks, index: 3, active: false });
});

it('does not silently retarget an explicitly selected reset after the CLI disappears', () => {
  expect(resetProvider(['a', 'b'], '', 'b')).toBe('b');
  expect(resetProvider(['a', 'b'], 'a', 'b')).toBe('a');
  const lost = resetProvider(['b'], 'a', 'b');
  expect(lost).toBeUndefined();
  expect(resetProvider(['a', 'b'], lost, 'a')).toBeUndefined();
  expect(resetProvider(['a', 'b'], 'a', 'a')).toBe('a');
});

describe('logins', () => {
  it('weighs each login in units of the largest plan and ends its samples at now', () => {
    const ls = logins(
      combined('Weekly', [
        ['max', win(40, '2026-11-06T00:00:00Z', [[NOW - HOUR, 30], [NOW + HOUR, 99]]), 20],
        ['pro', win(10, null), 2],
      ]),
      NOW,
    );
    expect(ls.map((l) => l.weight)).toEqual([1, 0.1]);
    expect(ls[0].samples).toEqual([
      [NOW - HOUR, 30],
      [NOW, 40],
    ]);
    expect(ls[0].length).toBe(WEEK);
    expect(ls[1].resetsAt).toBeNull();
    expect(capacity(ls)).toBeCloseTo(110);
    expect(remaining(ls)).toBeCloseTo(69);
  });

  it('keeps no sample newer than the snapshot it ends on, and holds the snapshot from its time', () => {
    const ls = logins(combined('Weekly', [['max', win(40, null, [[NOW - 2 * HOUR, 30], [NOW - HOUR, 45]]), 1]]), NOW, NOW - 90 * MIN);
    expect(ls[0].samples).toEqual([
      [NOW - 2 * HOUR, 30],
      [NOW - 90 * MIN, 40],
      [NOW, 40],
    ]);
    expect(burn(ls, NOW, 1)).toBeCloseTo(0);
  });

  it('carries the closed instances TokenGauge kept the samples of', () => {
    const past = [{ openedAt: NOW - 2 * WEEK, samples: [[NOW - WEEK - HOUR, 80]] as [number, number][] }];
    const ls = logins(combined('Weekly', [['max', { ...win(40, null), past }, 1]]), NOW);
    expect(ls[0].past).toEqual([{ opened: NOW - 2 * WEEK, samples: [[NOW - WEEK - HOUR, 80]] }]);
  });

  it('never backdates a figure that has no trail, such as a window reset since the snapshot', () => {
    const ls = logins(combined('Weekly', [['max', { ...win(0, null), trail: null }, 1]]), NOW, NOW - 90 * MIN);
    expect(ls[0].samples).toEqual([[NOW, 0]]);
  });
});

describe('recorded', () => {
  it('keeps readings through a reset and lets the newer window own overlapping timestamps', () => {
    const w = win(1, null, [[NOW - 5 * MIN, 0]]);
    w.past = [
      { openedAt: NOW - WEEK, samples: [[NOW - HOUR, 90], [NOW - 6 * MIN, 96], [NOW - 4 * MIN, 99]] },
      { openedAt: NOW - 5 * MIN, samples: [[NOW - 5 * MIN, 99], [NOW, 100]] },
    ];
    const ls = logins(combined('Weekly', [['work', w, 1]]), NOW);
    const history = ls.map(withHistory);
    expect(recorded(history)).toEqual({
      points: [[NOW - HOUR, 10], [NOW - 6 * MIN, 4], [NOW - 5 * MIN, 100], [NOW, 99]],
      refills: [{ at: NOW - 5 * MIN, name: 'work', gain: 96 }],
    });
    expect(burn(history, NOW, 3)).toBeCloseTo(7);
    expect(shares(history, NOW, 3)[0].own).toBeCloseTo(7);
    expect(ls[0].samples).toHaveLength(2);
  });

  it('does not count the gap between windows as a rise or backdate an unobserved login', () => {
    const l = login('a', 30, HOUR, [[NOW - 15 * MIN, 25]]);
    l.past = [{ opened: null, samples: [[NOW - HOUR, 5], [NOW - 30 * MIN, 10]] }];
    expect(burn([withHistory(l)], NOW, 1)).toBeCloseTo(10);
    const blind = { ...login('b', 0, null), past: l.past };
    expect(recorded([withHistory(l), withHistory(blind)]).points).toEqual([[NOW, 170]]);
  });

  it('starts once every login is known and marks a reset as a refill', () => {
    const ls = [
      login('a', 10, HOUR, [
        [NOW - 5 * HOUR, 20],
        [NOW - 3 * HOUR, 80],
        [NOW - 2 * HOUR, 5],
      ]),
      login('b', 50, HOUR, [[NOW - 4 * HOUR, 40]]),
    ];
    expect(knownFrom(ls)).toBe(NOW - 4 * HOUR);
    const r = recorded(ls);
    expect(r.points).toEqual([
      [NOW - 4 * HOUR, 140],
      [NOW - 3 * HOUR, 80],
      [NOW - 2 * HOUR, 155],
      [NOW, 140],
    ]);
    expect(r.refills).toEqual([{ at: NOW - 2 * HOUR, gain: 75, name: 'a' }]);
  });
});

describe('burn', () => {
  it('counts what the figures rose by over the hours asked, never a reset, a rise sampled across the start in part', () => {
    const ls = [
      login('a', 10, HOUR, [
        [NOW - 3 * HOUR, 20],
        [NOW - 2 * HOUR, 50],
        [NOW - HOUR, 4],
      ]),
      login('b', 30, HOUR, [[NOW - 3 * HOUR, 24]], 0.5),
    ];
    expect(burn(ls, NOW, 3)).toBeCloseTo((30 + 6 + 3) / 3);
    expect(burn(ls, NOW, 1)).toBeCloseTo(6 + 1);
  });

  it('measures only the time on record, and nothing under a quarter hour', () => {
    const ls = [login('a', 30, HOUR, [[NOW - 2 * HOUR, 10]])];
    expect(burn(ls, NOW, 6)).toBeCloseTo(10);
    expect(burn([login('a', 30, HOUR, [[NOW - 10 * MIN, 10]])], NOW, 1)).toBeNull();
    expect(burn([], NOW, 1)).toBeNull();
  });
});

describe('shares', () => {
  it("gives each login its own burn and its part of the pool's, which add up to the pool's", () => {
    const ls = [login('max', 40, 20 * HOUR, [[NOW - 2 * HOUR, 30]]), login('pro', 70, 20 * HOUR, [[NOW - 2 * HOUR, 50]], 0.25)];
    const each = shares(ls, NOW, 3);
    expect(each.map((s) => [s.name, s.left, s.own, s.pooled])).toEqual([
      ['max', 60, 5, 5],
      ['pro', 30, 10, 2.5],
    ]);
    expect(each.reduce((a, s) => a + s.pooled!, 0)).toBeCloseTo(burn(ls, NOW, 3)!);
  });

  it('says when a login runs dry at its own pace, unless its reset comes first or it is not burning', () => {
    const ls = [
      login('dry', 40, 20 * HOUR, [[NOW - 2 * HOUR, 30]]),
      login('saved', 40, 4 * HOUR, [[NOW - 2 * HOUR, 30]]),
      login('idle', 40, null, [[NOW - 2 * HOUR, 40]]),
    ];
    expect(shares(ls, NOW, 3).map((s) => s.empty)).toEqual([NOW + 12 * HOUR, null, null]);
    expect(shares(ls, NOW, 3)[2].own).toBe(0);
  });

  it('has no burn while too little is on record', () => {
    const [s] = shares([login('a', 30, HOUR, [[NOW - 10 * MIN, 10]])], NOW, 1);
    expect([s.own, s.pooled, s.empty, s.left]).toEqual([null, null, null, 70]);
  });
});

describe('project', () => {
  it('drains the login that resets soonest, then refills it at its reset', () => {
    const ls = [login('late', 0, 10 * HOUR), login('soon', 50, 4 * HOUR)];
    const p = project(ls, NOW, steady(10, NOW, []), NOW + 6 * HOUR);
    expect(p.points).toEqual([
      [NOW, 150],
      [NOW + 4 * HOUR, 110],
      [NOW + 4 * HOUR, 200],
      [NOW + 6 * HOUR, 180],
    ]);
    expect(p.refills).toEqual([{ at: NOW + 4 * HOUR, gain: 90, name: 'soon' }]);
    expect(p.firstEmpty).toBeNull();
    expect(p.poolEmpty).toBeNull();
  });

  it('moves on to the next login when one runs dry and says when the pool empties', () => {
    const ls = [login('a', 80, 10 * HOUR), login('b', 90, 20 * HOUR)];
    const p = project(ls, NOW, steady(10, NOW, []), NOW + 12 * HOUR);
    expect(p.firstEmpty).toEqual({ at: NOW + 2 * HOUR, name: 'a' });
    expect(p.poolEmpty).toBe(NOW + 3 * HOUR);
    expect(p.points).toContainEqual([NOW + 3 * HOUR, 0]);
    expect(p.refills).toEqual([{ at: NOW + 10 * HOUR, gain: 100, name: 'a' }]);
    expect(p.points.at(-1)).toEqual([NOW + 12 * HOUR, 80]);
  });

  it('spends a lighter plan faster in its own percent', () => {
    const p = project([login('pro', 0, 100 * HOUR, [], 0.1)], NOW, steady(1, NOW, []), NOW + 20 * HOUR);
    expect(p.firstEmpty?.at).toBe(NOW + 10 * HOUR);
  });

  it('opens an unopened window at its first spend', () => {
    const p = project([login('idle', 0, null)], NOW, steady(10, NOW, []), NOW + WEEK + HOUR);
    expect(p.firstEmpty).toEqual({ at: NOW + 10 * HOUR, name: 'idle' });
    expect(p.refills).toEqual([{ at: NOW + WEEK, gain: 100, name: 'idle' }]);
  });

  it('refills a reset already past at once, never stepping back', () => {
    const p = project([login('a', 70, -HOUR)], NOW, steady(0, NOW, []), NOW + HOUR);
    expect(p.refills).toEqual([{ at: NOW, gain: 70, name: 'a' }]);
    expect(p.points.every(([t], i) => !i || t >= p.points[i - 1][0])).toBe(true);
    expect(p.points.at(-1)).toEqual([NOW + HOUR, 100]);
  });

  it('says an empty pool is empty now', () => {
    expect(project([login('a', 100, HOUR)], NOW, steady(10, NOW, []), NOW + 2 * HOUR).poolEmpty).toBe(NOW);
  });

  it('only refills at no burn, and a window starts again after its reset', () => {
    const p = project([login('a', 40, HOUR)], NOW, steady(0, NOW, []), NOW + WEEK + 2 * HOUR);
    expect(p.refills.map((r) => r.at)).toEqual([NOW + HOUR]);
    expect(p.points.at(-1)).toEqual([NOW + WEEK + 2 * HOUR, 100]);
  });
});

const at = (day: number, hour: number, minute = 0) => new Date(2026, 10, 11 + day, hour, minute).getTime();
const MID = at(0, 0);

function mornings(from: number, to: number, start = 0): Point[] {
  const out: Point[] = [];
  let used = start;
  for (let d = from; d < to; d++) {
    out.push([at(d, 9), used]);
    used = Math.min(100, used + 9);
    out.push([at(d, 12), used]);
  }
  return out;
}

const week = (name: string, used: number, past: Point[], weight = 1): Login => ({
  name,
  weight,
  used,
  resetsAt: at(7, 0),
  length: WEEK,
  samples: [[MID, used]],
  trailed: false,
  seenUntil: MID,
  past: [{ opened: at(-7, 0), samples: past }],
});

describe('usual', () => {
  it("learns which hours of the week spend the pool, and what a week of them needs", () => {
    const u = usual([week('max', 0, mornings(-7, 0))], MID)!;
    expect(u.days).toBeCloseTo(6.5);
    expect(u.week).toBeCloseTo(63);
    expect(rateAt(u.slots)(at(1, 10))).toBeCloseTo(3);
    expect(rateAt(u.slots)(at(1, 15))).toBeCloseTo(0);
    expect(rateAt(u.slots)(at(1, 3))).toBeCloseTo(0);
  });

  it('learns the same week when an offer halved what part of it cost', () => {
    const offer = { from: at(-4, 0), until: at(7, 0), rate: 0.5 };
    let paid = 0;
    let was = 0;
    const halved = mornings(-7, 0).map(([t, used]): Point => {
      paid += (used - was) * (t > offer.from ? 0.5 : 1);
      was = used;
      return [t, paid];
    });
    const usualWeek = usual([week('max', 0, mornings(-7, 0))], MID)!;
    const u = usual([week('max', 0, halved)], MID, [offer])!;
    u.slots.forEach((v, i) => expect(v).toBeCloseTo(usualWeek.slots[i]));
    expect(usual([week('max', 0, halved)], MID)!.week).toBeLessThan(u.week);
    expect(rateAt(u.slots, [offer])(at(1, 10))).toBeCloseTo(1.5);
    expect(rateAt(u.slots, [offer])(at(8, 10))).toBeCloseTo(3);
  });

  it('spends a kept up burn at the full rate once an offer ends', () => {
    const offer = { from: NOW - 24 * HOUR, until: NOW + 10 * HOUR, rate: 0.5 };
    const ls = [login('max', 70, 3 * 24 * HOUR, [[NOW - HOUR, 69]])];
    expect(project(ls, NOW, steady(1, NOW, [offer]), NOW + 48 * HOUR).poolEmpty).toBeCloseTo(NOW + 20 * HOUR);
    expect(shares(ls, NOW, 1, null, [offer])[0].empty).toBeCloseTo(NOW + 20 * HOUR);
    const over = steady(1, NOW, [{ ...offer, until: NOW }]);
    expect([over.at(NOW), over.until(NOW)]).toEqual([1, Infinity]);
  });

  it('reads one workload the same whichever side of an offer it was measured on', () => {
    const offer = { from: NOW - HOUR, until: NOW + 100 * HOUR, rate: 0.5 };
    const ls = [login('max', 25, null, [[NOW - 3 * HOUR, 10], [NOW - 2 * HOUR, 16], [NOW - HOUR, 22]])];
    expect(burn(ls, NOW, 3, [offer])).toBeCloseTo(3);
    expect(shares(ls, NOW, 3, null, [offer])[0].own).toBeCloseTo(3);
    expect(burn(ls, NOW, 3)).toBeCloseTo(5);
  });

  it('reads each rise at its own rate, one the lookback or an offer cuts included', () => {
    const ended = { from: NOW - WEEK, until: NOW - HOUR, rate: 0.5 };
    const uneven = [login('max', 16, null, [[NOW - 3 * HOUR, 10], [NOW - 2 * HOUR, 13], [NOW - HOUR, 16]])];
    expect(burn(uneven, NOW, 3, [ended])).toBeCloseTo(4);
    const began = { from: NOW - HOUR, until: NOW + WEEK, rate: 0.5 };
    const sparse = [login('max', 9, null, [[NOW - 2 * HOUR, 0]])];
    expect(burn(sparse, NOW, 1, [began])).toBeCloseTo(3);
    expect(shares(sparse, NOW, 1, null, [began])[0].own).toBeCloseTo(3);
  });

  it('changes rate at the minute an offer ends, inside an hour', () => {
    const offer = { from: NOW - WEEK, until: NOW + 30 * MIN, rate: 0.5 };
    const ls = [login('max', 96, WEEK, [[NOW - HOUR, 92]])];
    const dry = NOW + 45 * MIN;
    expect(project(ls, NOW, steady(4, NOW, [offer]), NOW + 5 * HOUR).poolEmpty).toBeCloseTo(dry);
    expect(project(ls, NOW, weekly(Array(168).fill(8), [offer]), NOW + 5 * HOUR).poolEmpty).toBeCloseTo(dry);
    expect(shares(ls, NOW, 1, null, [offer])[0].empty).toBeCloseTo(dry);
  });

  it('says when a kept up burn empties a login however far off that is', () => {
    const offer = { from: NOW + 20 * 24 * HOUR, until: NOW + 34 * 24 * HOUR, rate: 0.5 };
    const ls = [login('max', 10, null, [[NOW - 4 * HOUR, 9]])];
    expect(shares(ls, NOW, 4, null, [offer])[0].empty).toBeCloseTo(NOW + 15 * 24 * HOUR);
    expect(shares([{ ...ls[0], samples: [[NOW - 4 * HOUR, 10], [NOW, 10]] }], NOW, 4, null, [offer])[0].empty).toBeNull();
  });

  it('weighs each login and counts only the hours every login is on record', () => {
    const big = week('max', 0, mornings(-7, 0));
    const small = { ...week('pro', 0, mornings(-3, 0)), weight: 0.5, past: [{ opened: at(-3, 0), samples: mornings(-3, 0) }] };
    const u = usual([big, small], MID)!;
    expect(u.days).toBeCloseTo(2.5);
    expect(rateAt(u.slots)(at(1, 10))).toBeCloseTo(4.5);
  });

  it('leaves out the hours every login sat full, since nothing could be spent in them', () => {
    const capped = [...mornings(-7, -3), [at(-3, 12), 100], [at(-1, 12), 100]] as Point[];
    const u = usual([week('max', 0, capped)], MID)!;
    expect(u.days).toBeCloseTo(4.5);
  });

  it('starts a week refilled in place where the instance before it was last seen', () => {
    const l: Login = {
      ...week('max', 9, []),
      resetsAt: at(1, 0),
      samples: [
        [at(-3, 12), 9],
        [MID, 9],
      ],
      trailed: true,
      past: [{ opened: at(-7, 0), samples: mornings(-7, -3) }],
    };
    const u = usual([l], MID)!;
    expect(u.days).toBeCloseTo(7);
    expect(rateAt(u.slots)(at(-5, 3))).toBeCloseTo(0);
    expect(rateAt(u.slots)(at(-4, 18))).toBeCloseTo(9 / 24);
  });

  it('takes no hours from a window with no trail, whatever its opening', () => {
    const l: Login = { ...week('max', 40, []), resetsAt: at(1, 0), past: [] };
    expect(usual([l], MID)).toBeNull();
  });

  it('names a login with no hours on record, since its spend is missing', () => {
    const blind: Login = { ...week('pro', 40, []), past: [] };
    expect(usual([week('max', 0, mornings(-7, 0)), blind], MID)!.unseen).toEqual(['pro']);
  });

  it('takes no hours from an empty trail held from an old snapshot', () => {
    const ls = logins(combined('Weekly', [['max', win(40, new Date(NOW + 24 * HOUR).toISOString(), []), 1]]), NOW, NOW - 3 * 24 * HOUR);
    expect(ls[0].trailed).toBe(false);
    expect(usual(ls, NOW)).toBeNull();
  });

  it('counts the current window only up to the snapshot, not the time held since', () => {
    const day = 24 * HOUR;
    const ls = logins(
      combined('Weekly', [['max', win(40, new Date(NOW + day).toISOString(), [[NOW - 3 * day, 30]]), 1]]),
      NOW,
      NOW - 3 * day + HOUR,
    );
    const u = usual(ls, NOW)!;
    expect(u.days).toBeGreaterThan(2.9);
    expect(u.days).toBeLessThan(3.1);
  });

  it('has no usual week with under a day on record', () => {
    const l = { ...week('max', 0, []), past: [{ opened: at(-1, 0), samples: mornings(-1, 0) }] };
    expect(usual([l], MID)).toBeNull();
  });

  it('gives each login its own usual burn and when it runs dry in a usual week', () => {
    const l = week('max', 95, mornings(-7, 0));
    const u = usual([l], MID)!;
    const [share] = shares([l], MID, 3, u);
    expect(share.own).toBeCloseTo(63 / 168);
    expect(share.empty).toBeCloseTo(at(0, 10, 40), -3);
  });
});

describe('usual, half an hour off UTC', () => {
  beforeAll(() => {
    vi.stubEnv('TZ', 'Asia/Kolkata');
  });
  afterAll(() => {
    vi.unstubAllEnvs();
  });

  it("keeps a morning's hours on the clock's hours", () => {
    const u = usual([week('max', 0, mornings(-7, 0))], at(0, 0))!;
    expect(rateAt(u.slots)(at(1, 9, 15))).toBeCloseTo(3);
    expect(rateAt(u.slots)(at(1, 8, 45))).toBeCloseTo(0);
    expect(rateAt(u.slots)(at(1, 12, 15))).toBeCloseTo(0);
  });
});

describe('the hour after, through daylight saving changes', () => {
  afterAll(() => {
    vi.unstubAllEnvs();
  });

  const walk = (from: number, steps: number) => {
    const out = [from];
    for (let i = 0; i < steps; i++) out.push(hourAfter(out.at(-1)!));
    return out;
  };

  it('moves on through the hour a clock goes back over', () => {
    vi.stubEnv('TZ', 'America/New_York');
    const hours = walk(Date.UTC(2026, 10, 1, 4), 4);
    expect(hours.slice(1).map((t, i) => t - hours[i])).toEqual([HOUR, HOUR, HOUR, HOUR]);
  });

  it('keeps to the hour after a clock moves by half of one', () => {
    vi.stubEnv('TZ', 'Australia/Lord_Howe');
    const hours = walk(Date.UTC(2026, 9, 3, 12), 24);
    expect(hours.slice(1).every((t, i) => t > hours[i] && new Date(t).getMinutes() === 0)).toBe(true);
  });
});

describe('project at an hourly pace', () => {
  it('holds the pool through hours that usually spend nothing', () => {
    const ls = [week('max', 0, [])];
    const pace = weekly(Array.from({ length: 168 }, (_, i) => (i % 24 >= 9 && i % 24 < 12 ? 3 : 0)), []);
    const { points } = project(ls, MID, pace, at(1, 0));
    const value = (t: number) => points.find(([p]) => p === t)?.[1];
    expect(value(at(0, 9))).toBeCloseTo(100);
    expect(value(at(0, 12))).toBeCloseTo(91);
    expect(value(at(0, 23))).toBeCloseTo(91);
  });
});

describe('pick', () => {
  it('takes the window picked, else the longest', () => {
    const five = combined('5 hours', [['a', win(1, null, [], 300), 1]]);
    const week = combined('Weekly', [['a', win(1, null), 1]]);
    expect(pick([five, week], undefined)).toBe(week);
    expect(pick([five, week], '5 hours')).toBe(five);
    expect(pick([five, week], 'gone')).toBe(week);
    expect(pick([], undefined)).toBeNull();
  });
});

describe('planned resets', () => {
  it('rejects a nonexistent local time instead of scheduling a different hour', () => {
    vi.stubEnv('TZ', 'America/New_York');
    try {
      expect(localReset('2027-03-14T02:30')).toBeNull();
      expect(localReset('2027-03-14T03:30')).toBe('2027-03-14T07:30:00.000Z');
      expect(localReset('')).toBeNull();
    } finally {
      vi.unstubAllEnvs();
    }
  });

  it('labels only the planned login when two logins refill together', () => {
    const a = login('natural', 50, HOUR);
    const b = { ...login('planned', 40, 4 * HOUR), plans: [NOW + HOUR] };
    const [first, second] = project([a, b], NOW, steady(0, NOW, []), NOW + 2 * HOUR).refills;
    expect(first.name).toBe('natural');
    expect(first.planned).toBeUndefined();
    expect(second.planned).toBe(true);
  });

  it('limits the usual pace forecast to fourteen days even with a distant plan', () => {
    const l = { ...login('work', 40, null), plans: [Date.UTC(2099, 0, 1)] };
    const slots = Array(168).fill(0.1);
    const week = { slots, days: 1, week: 16.8, own: [slots], unseen: [] };
    expect(shares([l], NOW, 3, week)[0].empty).toBeNull();
  });

  it('projects consecutive refills without changing the historical window or current balance', () => {
    const day = HOUR * 24;
    const window = { ...win(40, new Date(NOW + 6 * day).toISOString()), plannedResets: [NOW - HOUR, NOW + day, NOW + 2 * day] };
    const ls = logins(combined('Weekly', [['work', window, 1]]), NOW);
    expect(ls[0].resetsAt).toBe(NOW + 6 * day);
    expect(remaining(ls)).toBe(60);
    expect(shares(ls, NOW, 3)[0]).toMatchObject({ resetsAt: NOW + day, planned: true });
    const ahead = project(ls, NOW, steady(1, NOW, []), NOW + 7 * day);
    expect(ahead.refills).toEqual([
      { at: NOW + day, gain: 64, name: 'work', planned: true },
      { at: NOW + 2 * day, gain: 24, name: 'work', planned: true },
    ]);
    expect(remaining(ls)).toBe(60);
  });

  it('preserves an earlier regular deadline and spends the earliest login first', () => {
    const later = login('later', 50, 8 * HOUR);
    const early = { ...login('first', 50, 10 * HOUR), plans: [NOW + HOUR, NOW + 4 * HOUR] };
    const ahead = project([later, early], NOW, steady(10, NOW, []), NOW + 5 * HOUR);
    expect(ahead.refills.map((r) => r.gain)).toEqual([60, 30]);
    early.resetsAt = NOW + 30 * MIN;
    expect(shares([early], NOW, 1)[0].resetsAt).toBe(early.resetsAt);
    expect(project([early], NOW, steady(10, NOW, []), NOW + 2 * HOUR).refills.map((r) => r.gain)).toEqual([55, 5]);
  });
});
