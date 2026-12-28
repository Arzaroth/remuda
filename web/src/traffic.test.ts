import { describe, expect, it } from 'vitest';
import { KEPT, LEGS, LIGHTS, asks, cast, flights, fresh, line, loginId, lookout, merged, nextTurn, plan, reach, restFor, roomFor, since, stale, tally, took, trace, way, type Rest, type Try } from './traffic';

const NOW = 1_000_000_000;
const one = (n: number, call: number, more: Partial<Try> = {}): Try => ({
  n,
  call,
  key: 'laptop',
  provider: 'claude',
  model: 'fable',
  account: 'a',
  login: 'work',
  outcome: 'ok',
  movedOn: false,
  at: NOW,
  ms: 10,
  ...more,
});
const many = (count: number, from = 1) => Array.from({ length: count }, (_, i) => one(from + i, from + i));
const refused = (n: number, call: number) => one(n, call, { outcome: 'refused', movedOn: true });

describe('what the page holds', () => {
  it('adds only what it has not seen', () => {
    const held = merged([], many(3), true);
    expect(merged(held, many(5), true).map((t) => t.n)).toEqual([1, 2, 3, 4, 5]);
    expect(merged(held, [], true)).toBe(held);
  });
  it('starts over after a gap or a restart of remuda', () => {
    expect(merged(many(3), many(2, 9), true).map((t) => t.n)).toEqual([9, 10]);
    expect(merged(many(3), many(2), false).map((t) => t.n)).toEqual([1, 2]);
    expect(merged(many(3), [], false)).toEqual([]);
  });
  it('holds no more than the server does', () => {
    const held = merged(many(KEPT), many(10, KEPT + 1), true);
    expect([held.length, held[0].n]).toEqual([KEPT, 11]);
  });
});

describe('what is drawn', () => {
  it('leaves out what is seen, what is old and what a page was not watching', () => {
    const tries = [one(1, 1), one(2, 2, { at: NOW - 60_000 }), one(3, 3, { at: NOW - 2000 })];
    expect(fresh(tries, 1, NOW, true).map((t) => t.n)).toEqual([3]);
    expect(fresh(tries, 0, NOW, false)).toEqual([]);
  });
  it('draws nothing of the first answer, nor of the next after a loss', () => {
    const sight = lookout();
    const drawn = () => {
      const mine = sight.ask();
      const draws = mine.draws();
      mine.done();
      return draws;
    };
    expect([drawn(), drawn(), drawn()]).toEqual([false, true, true]);
    sight.lose();
    expect([drawn(), drawn()]).toEqual([false, true]);
  });
  it('draws neither an answer that was on its way during a loss nor the one that catches up', () => {
    const sight = lookout();
    sight.ask().done();
    const mine = sight.ask();
    expect(mine.draws()).toBe(true);
    sight.lose();
    expect(mine.draws()).toBe(false);
    mine.done();
    const next = sight.ask();
    expect(next.draws()).toBe(false);
    next.done();
    expect(sight.ask().draws()).toBe(true);
  });
  it('lets a try wait six seconds and no more', () => {
    expect([5999, 6000, 6001].map((ms) => stale(one(1, 1), NOW + ms))).toEqual([false, false, true]);
  });
  it('keeps to its limit in a burst, with the newest', () => {
    const out = flights(many(500), new Set());
    expect(out.map((f) => f.call)).toEqual([495, 496, 497, 498, 499, 500]);
    expect(out).toHaveLength(LIGHTS);
    expect(flights(many(500), new Set([1000, 1001, 1002, 1003, 1004]))).toHaveLength(1);
    expect(flights(many(500), new Set([1000, 1001, 1002, 1003, 1004, 1005]))).toEqual([]);
  });
  it('lets a request in the air go on to its next target', () => {
    const air = new Set([7, 1, 2, 3, 4, 5]);
    expect(flights([one(20, 7), one(21, 9)], air).map((f) => f.call)).toEqual([7]);
  });
  it('draws the last tries of a long fallback', () => {
    const tries = Array.from({ length: 10 }, (_, i) => refused(i + 1, 1));
    expect(flights(tries, new Set())[0].tries.map((t) => t.n)).toEqual([9, 10]);
    expect(LEGS).toBe(2);
  });
});

describe('requests', () => {
  it('groups tries by request, two at the same instant apart', () => {
    const got = asks([refused(1, 1), one(2, 2), one(3, 1)]);
    expect(got.map((a) => [a.call, a.tries.length, a.last.n])).toEqual([
      [2, 1, 2],
      [1, 2, 3],
    ]);
  });
  it('counts each request once, by how it ended', () => {
    const got = tally(
      asks([
        refused(1, 1),
        one(2, 1),
        one(3, 2, { outcome: 'refused' }),
        one(4, 3, { outcome: 'failed' }),
        one(5, 4, { outcome: 'canceled' }),
        refused(6, 5),
      ]),
    );
    expect(got).toEqual({ asks: 5, ok: 1, refused: 1, failed: 1, canceled: 1, moving: 1, elsewhere: 2 });
    expect(tally([]).asks).toBe(0);
  });
  it('counts a burst whole', () => {
    expect(tally(asks(many(500))).ok).toBe(500);
  });
  it('forgets what is no longer recent', () => {
    expect(since([one(1, 1, { at: NOW - 10 }), one(2, 2)], NOW - 5).map((t) => t.n)).toEqual([2]);
  });
  it('says how far back the counts go', () => {
    const clock = (ms: number) => `@${NOW - ms}`;
    expect(reach(many(3), 0, NOW, clock)).toBe('in the last 15 minutes');
    expect(reach(many(3), NOW - 60_000, NOW, clock)).toBe('since @60000, when remuda started');
    expect(reach(many(KEPT), 0, NOW, clock)).toBe(`since @0, the last ${KEPT} tries`);
    expect(reach([], 0, NOW, clock)).toBe('in the last 15 minutes');
  });
});

it('writes how long a request took', () => {
  expect([0, 480, 9949, 9950, 59_600, 125_000].map(took)).toEqual(['0.0 s', '0.5 s', '9.9 s', '10 s', '1 min 0 s', '2 min 5 s']);
});

describe('the map', () => {
  const crowd = Array.from({ length: 120 }, (_, i) =>
    one(i + 1, i + 1, { key: `key${i % 6}`, model: `m${i % 12}`, login: `l${i % 10}`, provider: i % 2 ? 'codex' : 'claude' }),
  );
  const rest: Rest = { provider: 'grok', model: 'grok-5', account: 'g', login: 'idle', ms: 5000 };
  const room = roomFor(1000)!;

  it('says how many it leaves out, and still counts them', () => {
    const c = cast(crowd, [], room);
    expect([c.keys.length, c.models.length, c.logins.length]).toEqual([5, 6, 6]);
    expect([c.keys, c.models, c.logins].map((s) => s[s.length - 1].name)).toEqual(['2 other keys', '7 other models', '5 other logins']);
    for (const s of [c.keys, c.models, c.logins]) expect(s.reduce((n, x) => n + x.count, 0)).toBe(120);
  });
  it('gives every try a way, through the others if need be', () => {
    const c = cast(crowd, [], room);
    const p = plan(c, 1000);
    for (const t of crowd) expect(way(p, c.at(t))).toMatch(/^M\d/);
    for (const l of [...c.links, ...c.hops]) expect(line(p, l)).toMatch(/^M\d/);
  });
  it('traces both attempts without lighting a different path between the same stops', () => {
    const tries = [
      refused(1, 1),
      one(2, 1, { model: 'opus', login: 'other', account: 'b' }),
      one(3, 2, { login: 'other', account: 'b' }),
      one(4, 3, { account: 'c' }),
    ];
    const c = cast(tries, [], room);
    const selected = trace(c, asks(tries)[0]);
    expect(c.links.filter(selected.includes)).toHaveLength(2);
    expect(c.hops.filter(selected.includes)).toEqual(c.hops.slice(0, 2));
    expect(selected.stops.size).toBe(5);
    expect(selected.stops.has(loginId(tries[3]))).toBe(false);
  });

  it('traces a grouped route using the same stops as the light', () => {
    const c = cast(crowd, [], room);
    const t = crowd.find((attempt) => c.at(attempt).model === 'm*')!;
    const selected = trace(c, asks([t])[0]);
    expect(selected.stops).toEqual(new Set(Object.values(c.at(t))));
    expect(c.links.filter(selected.includes)).toHaveLength(1);
    expect(c.hops.filter(selected.includes)).toHaveLength(1);
  });

  it('has room for a login at rest, without a line it did not take', () => {
    const c = cast(crowd, [rest], room);
    expect(c.logins.some((s) => s.name === 'idle' && s.count === 0)).toBe(true);
    expect(c.hops.some((h) => h.to === loginId(rest))).toBe(false);
  });
  it('keeps its order when the counts change', () => {
    const names = (tries: Try[]) => cast(tries, [], room).models.map((s) => s.name);
    const [a, b] = [one(1, 1, { model: 'a' }), one(2, 2, { model: 'b' })];
    expect(names([a, b])).toEqual(names([a, b, one(3, 3, { model: 'b' })]));
  });
  it('keeps the same name at two providers apart', () => {
    const c = cast([one(1, 1), one(2, 2, { provider: 'codex' })], [], room);
    expect([c.models.length, c.logins.length]).toEqual([2, 2]);
  });
  it('keeps two accounts apart when a name passed from one to the other', () => {
    const c = cast([one(1, 1), one(2, 2, { account: 'b' })], [{ ...rest, provider: 'claude', account: 'b', login: 'work' }], room);
    expect(c.logins.map((s) => [s.name, s.account, s.count])).toEqual([
      ['work', 'a', 1],
      ['work', 'b', 1],
    ]);
  });
  it('does not take a key for the ones it leaves out, whatever its name', () => {
    const named = ['*others', '*', 'k*', 'a', 'b', 'c', 'd'].flatMap((key, i) => Array.from({ length: 9 - i }, () => key));
    const tries = named.map((key, i) => one(i + 1, i + 1, { key }));
    const c = cast(tries, [], room);
    expect(c.keys.map((s) => s.name).sort()).toEqual(['*', '*others', '3 other keys', 'a', 'k*']);
    expect(new Set(c.keys.map((s) => s.id)).size).toBe(5);
    expect(c.keys.reduce((n, s) => n + s.count, 0)).toBe(tries.length);
  });
  it('draws only the ways tries took', () => {
    const c = cast([one(1, 1), one(2, 2, { key: 'ci', model: 'opus', login: 'home' })], [], room);
    expect([c.links.length, c.hops.length]).toEqual([2, 2]);
    expect(line(plan(c, 1000), { from: 'k:laptop', to: 'm:nowhere' })).toBe('');
  });
  it('names a key and a login that are gone', () => {
    const c = cast([one(1, 1, { key: null, login: null })], [], room);
    expect([c.keys[0].name, c.logins[0].name]).toEqual(['A removed key', 'No stored login']);
  });
  it('is for wide places only', () => {
    expect(roomFor(330)).toBeNull();
    expect(roomFor(600)).toEqual({ keys: 4, models: 5, logins: 5 });
  });
  it('stands empty', () => {
    const c = cast([], [], room);
    expect(plan(c, 1000).boxes.size).toBe(0);
  });
});

describe('rests', () => {
  it('never read as over while they last', () => {
    expect([1, 41_200, 60_000, 61_000, 3_600_000, 3_600_001].map(restFor)).toEqual(['1 s', '42 s', '1 min', '2 min', '1 h', '1 h 1 min']);
  });
  it('are looked at again only when their words change', () => {
    expect(nextTurn([])).toBeNull();
    expect(nextTurn([-5])).toBeNull();
    expect(nextTurn([41_200])).toBe(220);
    expect(nextTurn([125_000, 7_200_500])).toBe(520);
    expect(nextTurn([7_230_000])).toBe(30_020);
  });
});
