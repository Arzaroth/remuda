import { describe, expect, it } from 'vitest';
import { arrange, change, changed, changeText, cutShort, drift, FILTERS, kept, metered, modelRates, planLabel, plans, rate, ratedWeeks, removed, waiting, weights, type Week } from './value';
import type { Login } from './spend';

const DAY = 86_400_000;
const week = (n: number, over: Partial<Week> = {}): Week => ({
  provider: 'codex',
  login: 'work',
  account: 'd-work',
  openedAt: n * 7 * DAY,
  endsAt: (n + 1) * 7 * DAY,
  open: false,
  used: 50,
  usd: 50,
  usdPerPercent: 1,
  unattributedUsd: 0,
  partial: false,
  unpriced: false,
  ...over,
});

it('plots the same weeks that contribute to the quota-weighted plan comparison', () => {
  const small = week(0, { used: 20, usd: 20, unattributedUsd: 0.2 });
  const large = week(1, { used: 80, usd: 160, usdPerPercent: 2 });
  const excluded: Partial<Week>[] = [
    { open: true }, { missingFinal: true }, { partial: true }, { used: 0 },
    { unsplit: true }, { offer: 0.5 }, { unpriced: true },
    { unattributedUnpriced: true }, { unattributedUsd: 0.51 },
    { plans: [{ at: 1, name: 'Plus', weight: 1 }, { at: 2, name: 'Pro', weight: 20 }] },
  ];
  const weeks = [small, large, ...excluded.map((over, i) => week(i + 2, over))];
  expect(ratedWeeks(weeks)).toEqual([small, large]);
  expect(rate(weeks, weeks.length)).toBeCloseTo(1.8);
});

describe('weeks an offer touched', () => {
  const offer = { offer: 0.5, usdPerPercent: 2, usd: 100 };

  it('leaves them out of the comparison and the measured rate', () => {
    expect(rate([week(0), week(1, offer)])).toBe(1);
    expect(rate([week(0, { unsplit: true })])).toBeNull();
    expect(change([week(0), week(1, { usdPerPercent: 2 }), week(2, offer)])).toBeNull();
    expect(change([week(0), week(1, offer), week(2, { usdPerPercent: 1.5 })])).toBe(1.5);
    expect(change([week(0), week(1, { usdPerPercent: 2 }), week(2, { unsplit: true, usdPerPercent: null })])).toBeNull();
  });

  it('rates no model from them', () => {
    const intervals = [6, 6].map((used, i) => ({ from: i, until: i + 1, used, usd: { opus: 20 } }));
    expect(modelRates([week(0, { intervals })])).toHaveLength(1);
    expect(modelRates([week(0, { intervals, offer: 0.5 })])).toEqual([]);
  });

  it('does not call a part one a reset cut short, and hides an unsplit one as incomplete', () => {
    expect(cutShort(week(0, { endsAt: 2 * DAY }))).toBe(2);
    expect(cutShort(week(0, { endsAt: 2 * DAY, weekOpenedAt: 0, continues: true }))).toBeNull();
    const later = { openedAt: 2 * DAY, weekOpenedAt: 0 };
    expect(cutShort(week(0, later))).toBeNull();
    expect(cutShort(week(0, { ...later, endsAt: 3 * DAY }))).toBe(3);
    expect(kept(week(0, { unsplit: true }), { ...FILTERS, incomplete: true }, 8 * DAY)).toBe(false);
  });
});

describe('Claude model value', () => {
  const withSpend = (...rows: [number, Record<string, number>][]) => week(0, {
    provider: 'claude',
    intervals: rows.map(([used, usd], i) => ({ from: i * 3600000, until: (i + 1) * 3600000, used, usd })),
  });

  it('uses the total change per dollar, including spend when the gauge stayed flat', () => {
    const [opus] = modelRates([withSpend([0, { opus: 10 }], [6, { opus: 20 }])]);
    expect(opus).toMatchObject({ model: 'opus', count: 2, usd: 30 });
    expect(opus.perDollar).toBeCloseTo(0.2);
    expect(modelRates([week(0)])).toEqual([]);
  });

  it('separates mixed intervals across the visible weeks without assigning points in proportion to price', () => {
    const older = withSpend([12, { opus: 100, fable: 10 }], [7, { opus: 50, fable: 10 }]);
    const newer = withSpend([21, { opus: 10, fable: 100 }], [11, { opus: 10, fable: 50 }]);
    const [opus, fable] = modelRates([older, newer]);
    expect(opus.perDollar).toBeCloseTo(0.1);
    expect(fable.perDollar).toBeCloseTo(0.2);
    expect(modelRates([older]).map((r) => r.perDollar)).toEqual([null, null]);
  });

  it('can recover equal rates for different versions', () => {
    const rows = modelRates([withSpend([10, { 'opus-5': 90, 'opus-5-5': 10 }], [10, { 'opus-5': 10, 'opus-5-5': 90 }])]);
    expect(rows).toHaveLength(2);
    for (const r of rows) expect(r.perDollar).toBeCloseTo(0.1);
  });

  it('withholds inseparable, tiny and single observations without hiding an independent model', () => {
    const rows = modelRates([withSpend(
      [15, { opus: 50, fable: 100 }], [30, { opus: 100, fable: 200 }],
      [8, { sonnet: 80 }], [6, { sonnet: 60 }], [5, { once: 50 }],
      [0, { haiku: 0.1 }], [1, { haiku: 0.1 }],
    )]);
    expect(rows.filter((r) => r.perDollar != null).map((r) => r.model)).toEqual(['sonnet']);
    expect(rows.find((r) => r.model === 'sonnet')?.perDollar).toBeCloseTo(0.1);
  });

  it('keeps a model its own slope beside two that always run together', () => {
    const mix: [number, number][] = [[1, 10], [2, 100], [3, 20], [1, 80], [2, 5]];
    const rows = modelRates([withSpend(...mix.map(([k, s]): [number, Record<string, number>] =>
      [15 * k + 0.3 * s, { opus: 50 * k, fable: 100 * k, sonnet: s }]))]);
    const rate = (model: string) => rows.find((r) => r.model === model)?.perDollar;
    expect(rate('sonnet')).toBeCloseTo(0.3);
    expect(rate('opus')).toBeNull();
    expect(rate('fable')).toBeNull();
  });

  it('leaves a few cents of one model out of the fit of the model beside it', () => {
    const rows = modelRates([withSpend(
      [11, { opus: 100, haiku: 0.02 }], [9, { opus: 100, haiku: 0.05 }], [10, { opus: 100, sonnet: 0.01 }],
    )]);
    expect(rows.map((r) => r.model)).toEqual(['opus', 'haiku', 'sonnet']);
    expect(rows[0].perDollar).toBeCloseTo(0.1);
    expect(rows[1]).toMatchObject({ count: 2, perDollar: null, error: null });
    expect(rows[2]).toMatchObject({ count: 1, perDollar: null });
  });

  it('rates a model that hardly moves the week instead of withholding it', () => {
    const flat = modelRates([withSpend(
      ...Array.from({ length: 5 }, (): [number, Record<string, number>] => [5, { opus: 50 }]),
      ...Array.from({ length: 5 }, (): [number, Record<string, number>] => [0, { sonnet: 50 }]),
    )]);
    expect(flat.find((r) => r.model === 'opus')?.perDollar).toBeCloseTo(0.1);
    expect(flat.find((r) => r.model === 'sonnet')?.perDollar).toBe(0);

    const below = modelRates([withSpend(
      [10, { a: 100 }], [10, { a: 100 }], [10, { a: 100, b: 100 }], [9, { a: 100, b: 100 }],
    )]);
    expect(below.find((r) => r.model === 'b')?.perDollar).toBe(0);
  });

  it('withholds a model whose own spend, apart from the others, is worth under two points', () => {
    const rows = modelRates([withSpend(
      [10, { a: 100, b: 20 }], [10, { a: 100, b: 20 }], [40, { a: 100, b: 30 }], [70, { a: 100, b: 40 }],
    )]);
    expect(rows.find((r) => r.model === 'b')).toMatchObject({ usd: 110, perDollar: null });
  });

  it('gives the error of a rate once enough intervals are spare to measure it', () => {
    const steady = (n: number) => modelRates([withSpend(
      ...Array.from({ length: n }, (): [number, Record<string, number>] => [1, { opus: 10 }]),
    )])[0];
    expect(steady(3).error).toBeNull();
    expect(steady(6).perDollar).toBeCloseTo(0.1);
    expect(steady(6).error).toBeCloseTo(Math.sqrt(1 / 6) / 60);

    const shared = modelRates([withSpend(
      ...Array.from({ length: 6 }, (_, i): [number, Record<string, number>] => [4, i % 2 ? { a: 1, b: 9 } : { a: 6, b: 4 }]),
    )]).find((r) => r.model === 'a');
    expect(shared?.perDollar).toBeCloseTo(0.4);
    expect(shared?.error).toBeCloseTo(0.05907, 4);
    const apart = modelRates([0, 1, 2].map(() => withSpend([1, { opus: 10 }], [1, { opus: 10 }])))[0];
    expect(apart.error).toBeCloseTo(Math.sqrt(6 / 12) / 60);

    const [uneven] = modelRates([withSpend(
      ...Array.from({ length: 6 }, (_, i): [number, Record<string, number>] => [i % 2 ? 20 : 0, { opus: 100 }]),
    )]);
    expect(uneven.perDollar).toBeCloseTo(0.1);
    expect(uneven.error).toBeCloseTo(1.2 * Math.sqrt(1 / 600));
  });

  it('widens the error when the largest hours are the ones that miss', () => {
    const [opus] = modelRates([withSpend(
      ...Array.from({ length: 8 }, (): [number, Record<string, number>] => [1, { opus: 10 }]),
      [80, { opus: 1000 }],
      [120, { opus: 1000 }],
    )]);
    expect(opus.perDollar).toBeCloseTo(0.1);
    expect(opus.error).toBeCloseTo((Math.SQRT2 * 20) / (1 - 1000 / 2080) / 2080);
    expect(opus.error!).toBeGreaterThan(3 * Math.sqrt((800 / 1000 / 9) * 2080) / 2080);
  });

  it('rates a model whose spend is worth exactly two points', () => {
    const [opus] = modelRates([withSpend([1, { opus: 10 }], [1, { opus: 10 }])]);
    expect(opus.perDollar).toBeCloseTo(0.1);
  });

  describe('weeks apart', () => {
    const spent = (opened: number, used: number[], usd: (i: number) => Record<string, number> = () => ({ opus: 100 })) => ({
      ...withSpend(...used.map((n, i): [number, Record<string, number>] => [n, usd(i)])),
      openedAt: opened,
    });
    const flat = (n: number, used: number) => Array.from({ length: n }, () => used);
    const noisy = (base: number) => Array.from({ length: 10 }, (_, i) => base + (i % 2 ? 4 : -4));
    const steady = spent(1, flat(9, 100));

    it('names the model, the earlier week first', () => {
      const moved = drift([spent(2, flat(9, 130)), steady]);
      expect(moved).toMatchObject({ model: 'opus', earlier: { week: steady }, later: { week: { openedAt: 2 } } });
      expect(moved?.earlier.perDollar).toBeCloseTo(1);
      expect(moved?.later.perDollar).toBeCloseTo(1.3);
    });

    it('takes the widest pair of one model', () => {
      expect(drift([steady, spent(2, flat(9, 130)), spent(3, flat(9, 400))])).toMatchObject({
        earlier: { week: steady },
        later: { week: { openedAt: 3 } },
      });
      expect(drift([steady, spent(2, flat(9, 130), () => ({ fable: 100 }))])).toBeNull();
      expect(drift([steady])).toBeNull();
    });

    it('needs the rates a quarter apart', () => {
      expect(drift([steady, spent(2, flat(9, 120))])).toBeNull();
    });

    it('needs them four of their joint errors apart', () => {
      expect(drift([spent(1, noisy(10)), spent(2, noisy(17))])).toBeNull();
      expect(drift([spent(1, noisy(10)), spent(2, noisy(19))])).toMatchObject({ model: 'opus' });
    });

    it('needs eight intervals to spare in each week, however many a model has', () => {
      expect(drift([steady, spent(2, flat(8, 130))])).toBeNull();
      const beside = (i: number): Record<string, number> => (i % 2 ? { opus: 100, fable: 100 } : { opus: 100 });
      const mixed = (opus: number) => Array.from({ length: 9 }, (_, i) => opus + (i % 2 ? 100 : 0));
      expect(modelRates([spent(2, mixed(400), beside)])[0]).toMatchObject({ model: 'opus', count: 9 });
      expect(drift([spent(1, mixed(100), beside), spent(2, mixed(400), beside)])).toBeNull();
    });
  });

  it('says the matched hours wait once a silent machine leaves a whole hour out', () => {
    const weeks = [week(0), week(1)];
    const until = 14 * DAY - 3_600_000;
    expect(waiting(weeks, until, 15 * DAY)).toBe(until);
    expect(waiting(weeks, until + 1, 15 * DAY)).toBeNull();
    expect(waiting(weeks, until - DAY, until - DAY + 3_600_000)).toBe(until - DAY);
    expect(waiting(weeks, until - DAY, until - DAY + 3_600_000 - 1)).toBeNull();
    expect(waiting(weeks, null, 1e12)).toBeNull();
    expect(waiting(weeks, undefined, 1e12)).toBeNull();
  });

  it('ignores an interval with no spend and puts the most spend first', () => {
    const rows = modelRates([withSpend(
      [1, { small: 10 }], [1, { small: 10 }], [10, { big: 100 }], [10, { big: 100 }], [5, {}], [10, { big: 100 }],
    )]);
    expect(rows.map((r) => [r.model, r.count])).toEqual([['big', 3], ['small', 2]]);
    expect(rows[0].perDollar).toBeCloseTo(0.1);
  });
});

describe('value', () => {
  it('puts a week counted from a reset\'s leftover back on the meter', () => {
    expect(metered(week(1, { baseline: 10, used: 10, meter: 20 }))).toBe(20);
    expect(metered(week(1, { baseline: 10, used: 0, meter: 4 }))).toBe(4);
    expect(metered(week(1, { baseline: 0, used: 10, meter: 10 }))).toBeNull();
    expect(metered(week(1, { used: 10 }))).toBeNull();
  });

  it('groups the weeks by login and account, oldest first, newest login first', () => {
    const got = plans([week(1), week(3, { login: 'perso' }), week(2), week(0, { login: null }), week(4, { account: 'd-old' })]);
    expect(got.map((p) => p.login)).toEqual(['work', 'perso', 'work']);
    expect(got[0].weeks.map((w) => w.account)).toEqual(['d-old']);
    expect(got[2].weeks.map((w) => w.openedAt)).toEqual([7 * DAY, 14 * DAY]);
  });

  it('starts fresh at an upgrade, a return to a tier or a gap in plan history', () => {
    const plus = { at: 1, name: 'Plus', weight: 1 };
    const pro = { at: 2, name: 'Pro', weight: 20 };
    const ps = plans([
      week(0), week(1, { plans: [plus] }), week(2, { plans: [pro] }),
      week(3, { plans: [plus] }), week(4, { plans: [{ ...plus, at: 5 }] }),
      week(5, { plans: [plus, pro], usdPerPercent: null }), week(6, { plans: [pro], open: true }),
      week(1, { login: 'other' }),
    ]);
    const work = ps.filter((p) => p.login === 'work');
    expect(work.map(planLabel)).toEqual(['Pro', 'Plus → Pro', 'Plus', 'Pro', 'Plus', 'Plan unrecorded']);
    expect(work[2].weeks).toHaveLength(2);
    expect(rate(work[1].weeks)).toBeNull();
    expect(weights(ps, { codex: { work: 20, other: 1 } }).size).toBe(0);
  });

  it('separates identically named tiers and never measures a former weight as current', () => {
    const tier = (weight: number) => [{ at: 1, name: 'Team', weight }];
    const ps = plans([week(1, { plans: tier(1) }), week(2, { plans: tier(5) }), week(2, { login: 'other' })]);
    expect(ps).toHaveLength(3);
    expect(weights(ps, { codex: { work: 1, other: 1 } }).size).toBe(0);
    expect(weights(ps, { codex: { work: 5, other: 1 } }).size).toBe(2);
  });

  it('keeps Fable spend and limits separate from weekly comparisons and plan weights', () => {
    const all = week(1, { provider: 'claude', usd: 344, used: 52 });
    const fable = week(1, { provider: 'claude', fable: true, usd: 292, used: 96 });
    const other = week(1, { provider: 'claude', login: 'other' });
    const rows = [fable, other, all];
    expect(plans(rows).find((p) => p.login === 'work')?.weeks).toEqual([all]);
    const [scoped] = plans(rows, true);
    expect(scoped.weeks).toEqual([fable]);
    expect(rate(scoped.weeks)).toBeCloseTo(292 / 96);
    expect(weights([scoped, ...plans(rows)], { claude: { work: 2, other: 1 } }).has(scoped)).toBe(false);
  });

  it('shows expired trails without using them as completed weeks or weight references', () => {
    const stale = week(2, { missingFinal: true, usdPerPercent: null, usd: 900 });
    expect(change([week(0), week(1), stale])).toBeNull();
    expect(rate([week(0), stale])).toBe(1);
    expect(weights(plans([stale, week(2, { login: 'pro' })]), { codex: { work: 20, pro: 2 } }).size).toBe(0);
    expect(kept(stale, FILTERS, 22 * DAY)).toBe(true);
    expect(kept(stale, { ...FILTERS, incomplete: true }, 22 * DAY)).toBe(false);
  });

  it('compares the last closed week with up to four before it', () => {
    const weeks = [0.5, 1, 1, 1, 1, 2].map((v, n) => week(n, { usdPerPercent: v }));
    expect(change([...weeks, week(6, { open: true, usdPerPercent: 9 })])).toBe(2);
    expect(change([week(0), week(1, { partial: true })])).toBeNull();
    expect(change([week(0), week(1, { unpriced: true, usdPerPercent: 0 })])).toBeNull();
    expect(change([week(0)])).toBeNull();
  });

  it('says how it moved', () => {
    expect(changeText(2)).toBe('2.0x the weeks before');
    expect(changeText(0.5)).toBe('50% under the weeks before');
    expect(changeText(1.02)).toBe('about the same as the weeks before');
  });

  it('prices a percent over the last four whole closed weeks with use', () => {
    const weeks = [
      week(0, { usd: 1000, used: 10 }),
      week(1, { usd: 100, used: 50 }),
      week(2, { usd: 300, used: 50 }),
      week(3, { usd: 50, used: 0 }),
      week(4, { usd: 999, used: 50, partial: true }),
      week(4, { usd: 999, used: 50, unattributedUsd: 20 }),
      week(5, { usd: 200, used: 100 }),
      week(6, { usd: 400, used: 100 }),
      week(7, { usd: 999, used: 20, open: true }),
    ];
    expect(rate(weeks)).toBeCloseTo((100 + 300 + 200 + 400) / 300);
    expect(rate([week(0, { open: true })])).toBeNull();
  });

  it('leaves out a week whose spend no login claims had no price', () => {
    expect(rate([week(0, { usd: 100, used: 50 }), week(1, { usd: 900, used: 50, unattributedUnpriced: true })])).toBeCloseTo(2);
  });

  it("measures each login's weight against the largest plan's dollars per percent", () => {
    const ps = plans([
      week(1, { login: 'max', usd: 200, used: 100 }),
      week(1, { login: 'pro', usd: 25, used: 100 }),
      week(1, { login: 'lone', provider: 'claude', usd: 25, used: 100 }),
    ]);
    const got = weights(ps, { codex: { max: 20, pro: 2 }, claude: { lone: 5 } });
    const of = (login: string) => got.get(ps.find((p) => p.login === login)!);
    expect(of('max')).toEqual({ advertised: 1, measured: 1 });
    expect(of('pro')!.advertised).toBeCloseTo(0.1);
    expect(of('pro')!.measured).toBeCloseTo(0.125);
    expect(of('lone')).toBeUndefined();
  });

  it('measures only against the largest plan', () => {
    const ps = plans([week(1, { login: 'pro', usd: 25, used: 100 }), week(1, { login: 'plus', usd: 10, used: 100 })]);
    expect(weights(ps, { codex: { max: 20, pro: 2, plus: 1 } }).size).toBe(0);
  });

  it('sets the measurement on the account it measured, not an older one under the same name', () => {
    const ps = plans([
      week(0, { login: 'max', account: 'old', usd: 900, used: 100 }),
      week(2, { login: 'max', account: 'new', usd: 200, used: 100 }),
      week(2, { login: 'pro', usd: 25, used: 100 }),
    ]);
    const got = weights(ps, { codex: { max: 20, pro: 2 } });
    expect(got.get(ps.find((p) => p.weeks[0].account === 'new')!)).toEqual({ advertised: 1, measured: 1 });
    expect(got.has(ps.find((p) => p.weeks[0].account === 'old')!)).toBe(false);
  });

  it('says after how many days a reset cut a week short', () => {
    expect(cutShort(week(0))).toBeNull();
    expect(cutShort(week(0, { endsAt: 3 * DAY }))).toBe(3);
    expect(cutShort(week(0, { endsAt: DAY, open: true }))).toBeNull();
    expect(cutShort(week(0, { endsAt: 7 * DAY - DAY / 48 }))).toBeNull();
  });

  it('keeps a week only when every filter lets it through', () => {
    const now = Date.UTC(2026, 10, 12);
    const at = (ms: number, over: Partial<Week> = {}) => week(0, { openedAt: ms, endsAt: ms + 7 * DAY, ...over });
    const f = (over: Partial<typeof FILTERS>) => ({ ...FILTERS, ...over });
    expect(kept(at(Date.UTC(2026, 9, 1)), f({ months: 1 }), now)).toBe(false);
    expect(kept(at(Date.UTC(2026, 9, 8)), f({ months: 1 }), now)).toBe(true);
    expect(kept(at(Date.UTC(2025, 9, 1)), f({}), now)).toBe(true);
    expect(kept(week(0, { used: 9 }), f({ minUsed: 10 }), now)).toBe(false);
    expect(kept(week(0, { used: 10 }), f({ minUsed: 10 }), now)).toBe(true);
    expect(kept(week(0, { unattributedUsd: 5 }), f({ unclaimed: true }), now)).toBe(false);
    expect(kept(week(0, { unattributedUsd: 0.001 }), f({ unclaimed: true }), now)).toBe(true);
    expect(kept(week(0, { open: true }), f({ open: true }), now)).toBe(false);
    expect(kept(week(0, { partial: true }), f({ incomplete: true }), now)).toBe(false);
    expect(kept(week(0, { unpriced: true }), f({ incomplete: true }), now)).toBe(false);
    expect(kept(week(0, { usd: 0 }), f({ idle: true }), now)).toBe(false);
    expect(kept(week(0, { endsAt: 2 * DAY }), f({ cut: true }), now)).toBe(false);
    expect(kept(week(0, { usd: 0, open: true, partial: true, endsAt: DAY }), FILTERS, now)).toBe(true);
  });

  it('counts the filters changed, the order aside', () => {
    expect(changed(FILTERS)).toBe(0);
    expect(changed({ ...FILTERS, order: 'name' })).toBe(0);
    expect(changed({ ...FILTERS, months: 3, removed: false })).toBe(2);
  });

  it('calls a login removed when the store dropped its account', () => {
    const logins: Record<string, Login> = {
      'd-work': { provider: 'codex', name: 'work' },
      'd-old': { provider: 'codex', name: 'old', removed: true },
    };
    const [work] = plans([week(0)]);
    const [old] = plans([week(0, { account: 'd-old' })]);
    const [lost] = plans([week(0, { account: 'd-lost' })]);
    const [unknown] = plans([week(0, { account: null })]);
    const [stranger] = plans([week(0, { login: 'axeo', account: null })]);
    expect([work, old, lost, unknown, stranger].map((p) => removed(p, logins))).toEqual([false, true, true, false, true]);
    expect(removed(old, undefined)).toBe(false);
  });

  it('shows one history per account while preserving plan boundaries, filters and account reuse', () => {
    const team = [{ name: 'Team', at: 2, weight: 6.25 }];
    const ps = plans([
      week(0, { account: 'different' }), week(1), week(2),
      week(3, { plans: team, open: true }), week(4, { provider: 'claude' }),
    ]);
    const result = arrange(ps, FILTERS, undefined, 40 * DAY);
    expect(result.shown).toHaveLength(3);
    const card = result.shown[1];
    expect(card.weeks.map((w) => w.openedAt)).toEqual([7 * DAY, 14 * DAY, 21 * DAY]);
    expect(card.periods.map((r) => [planLabel(r.plan), r.weeks.length])).toEqual([['Team', 1], ['Plan unrecorded', 2]]);
    const closed = arrange(ps, { ...FILTERS, open: true }, undefined, 40 * DAY);
    expect(closed.shown[1].hidden).toBe(1);
    expect(closed.empty).toHaveLength(0);
    expect(planLabel(closed.shown[1].plan)).toBe('Plan unrecorded');
  });

  it('sorts by all eligible shown weeks and preserves the filtered weeks for each summary', () => {
    const ps = plans([
      week(0, { usd: 1000, usdPerPercent: 20 }),
      ...[1, 2, 3, 4, 5].map((n) => week(n, { plans: [{ name: 'Team', at: 1 }], used: n === 5 ? 5 : 50, usd: n === 5 ? 50 : 250, usdPerPercent: n === 5 ? 10 : 5 })),
      week(1, { login: 'other', account: 'different', usd: 500, usdPerPercent: 10 }),
    ]);
    const result = arrange(ps, { ...FILTERS, order: 'value', minUsed: 10 }, undefined, 60 * DAY);
    expect(result.shown.map((s) => s.plan.login)).toEqual(['other', 'work']);
    const latest = result.shown[1].periods[0];
    expect(change(latest.weeks)).toBe(1);
    expect(change(latest.plan.weeks)).toBe(2);
  });

  it('arranges the logins left after the filters and names those it left out', () => {
    const logins: Record<string, Login> = {
      'd-work': { provider: 'codex', name: 'work' },
      'd-perso': { provider: 'codex', name: 'perso' },
      'd-team': { provider: 'codex', name: 'team' },
      'd-old': { provider: 'codex', name: 'old', removed: true },
    };
    const ps = plans([
      week(5, { usd: 50, usdPerPercent: 1 }),
      week(4, { usd: 10, used: 5 }),
      week(4, { login: 'perso', account: 'd-perso', usd: 200, usdPerPercent: 4 }),
      week(3, { login: 'team', account: 'd-team', used: 2, usd: 1 }),
      week(2, { login: 'old', account: 'd-old' }),
    ]);
    const now = 100 * DAY;
    const got = arrange(ps, { ...FILTERS, minUsed: 10 }, logins, now);
    expect(got.shown.map((s) => [s.plan.login, s.weeks.length, s.hidden])).toEqual([
      ['work', 1, 1],
      ['perso', 1, 0],
    ]);
    expect(got.empty.map((p) => p.login)).toEqual(['team']);
    expect(got.gone.map((p) => p.login)).toEqual(['old']);
    expect(arrange(ps, { ...FILTERS, order: 'value' }, logins, now).shown.map((s) => s.plan.login)).toEqual(['perso', 'work', 'team']);
    expect(arrange(ps, { ...FILTERS, order: 'name' }, logins, now).shown.map((s) => s.plan.login)).toEqual(['perso', 'team', 'work']);
    expect(arrange(ps, { ...FILTERS, removed: false }, logins, now).gone).toEqual([]);
  });

  it('goes back a month to the last day of a shorter month', () => {
    const now = new Date(2026, 2, 31).getTime();
    const ends = new Date(2026, 1, 28, 12).getTime();
    expect(kept(week(0, { openedAt: ends - 7 * DAY, endsAt: ends }), { ...FILTERS, months: 1 }, now)).toBe(true);
    expect(kept(week(0, { openedAt: ends - 8 * DAY, endsAt: ends - DAY }), { ...FILTERS, months: 1 }, now)).toBe(false);
  });

  it('orders by the latest week the filters left, and by value over every shown week', () => {
    const ps = plans([
      week(5, { used: 1 }),
      week(2),
      week(4, { login: 'perso', account: 'd-perso' }),
      week(0, { login: 'team', account: 'd-team', usd: 500 }),
      ...[1, 2, 3, 4].map((n) => week(n, { login: 'team', account: 'd-team', usd: 10 })),
      week(3, { login: 'solo', account: 'd-solo', usd: 100 }),
    ]);
    const now = 100 * DAY;
    expect(arrange(ps, { ...FILTERS, minUsed: 10 }, undefined, now).shown.map((s) => s.plan.login)).toEqual(['perso', 'team', 'solo', 'work']);
    expect(arrange(ps, { ...FILTERS, order: 'value' }, undefined, now).shown.map((s) => s.plan.login)).toEqual(['team', 'solo', 'work', 'perso']);
  });
});
