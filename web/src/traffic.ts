export type Try = {
  n: number;
  call: number;
  key: string | null;
  provider: string;
  model: string;
  account: string | null;
  login: string | null;
  outcome: 'ok' | 'refused' | 'failed' | 'canceled';
  movedOn: boolean;
  at: number;
  ms: number;
};
export type Rest = { provider: string; model: string; account: string; login: string; ms: number };
export type TrafficAnswer = { since: number; now: number; tries: Try[]; rests: Rest[] };

/** What the counts and the map look back on. */
export const RECENT = 15 * 60_000;
/** As many tries as the server keeps. */
export const KEPT = 512;
/** Requests drawn at once. */
export const LIGHTS = 6;
/** Tries drawn of one request. */
export const LEGS = 2;
/** The server looks for changes every two seconds. Past this, a try is old news. */
const FRESH = 6000;

/** The tries held, with an answer's new ones. A gap or a new run of remuda starts over. */
export function merged(held: Try[], tries: Try[], sameRun: boolean): Try[] {
  const last = held.length && sameRun ? held[held.length - 1].n : 0;
  const news = tries.filter((t) => t.n > last);
  if (!news.length) return sameRun ? held : [];
  const joined = sameRun && news[0].n === last + 1 ? [...held, ...news] : news;
  return joined.slice(-KEPT);
}

export const stale = (t: Try, now: number) => now - t.at > FRESH;

/** The tries to draw out of an answer: none for a page that was not watching, nor any that ended a while ago. */
export const fresh = (tries: Try[], after: number, now: number, watching: boolean) =>
  watching ? tries.filter((t) => t.n > after && !stale(t, now)) : [];

/**
 * Whether an answer's tries may be drawn. Not after the page lost sight of the
 * proxy, even while that answer was on its way: the next one catches up first.
 */
export function lookout() {
  let lost = 1;
  let caught = 0;
  return {
    lose: () => void lost++,
    ask() {
      const seen = lost;
      return { draws: () => caught === seen && lost === seen, done: () => void (caught = seen) };
    },
  };
}

export type Ask = { call: number; key: string | null; tries: Try[]; last: Try };

/** One entry per client request, by when it was last heard of. */
export function asks(tries: Try[]): Ask[] {
  const calls = new Map<number, Try[]>();
  for (const t of tries) {
    const had = calls.get(t.call);
    calls.delete(t.call);
    calls.set(t.call, had ? [...had, t] : [t]);
  }
  return [...calls].map(([call, tries]) => ({ call, key: tries[0].key, tries, last: tries[tries.length - 1] }));
}

export const since = (tries: Try[], from: number) => tries.filter((t) => t.at >= from);

export type Tally = { asks: number; ok: number; refused: number; failed: number; canceled: number; moving: number; elsewhere: number };

/** How requests ended. One whose next target has not answered yet is `moving`, and has no outcome. */
export function tally(all: Ask[]): Tally {
  const t: Tally = { asks: all.length, ok: 0, refused: 0, failed: 0, canceled: 0, moving: 0, elsewhere: 0 };
  for (const a of all) {
    if (a.last.movedOn) t.moving++;
    else t[a.last.outcome]++;
    if (a.tries.some((x) => x.movedOn)) t.elsewhere++;
  }
  return t;
}

/** Where the counts begin, as words, given when this run of remuda began. */
export function reach(tries: Try[], began: number, now: number, clock: (ms: number) => string): string {
  const from = now - RECENT;
  if (tries.length === KEPT && tries[0].at > from) return `since ${clock(tries[0].at)}, the last ${KEPT} tries`;
  if (began > from) return `since ${clock(began)}, when remuda started`;
  return 'in the last 15 minutes';
}

export type Flight = { call: number; tries: Try[] };

/**
 * The requests to draw now. One already drawn takes its next tries along. Past
 * the limit the newest are drawn, and the rest are only counted, so that
 * nothing waits in line.
 */
export function flights(news: Try[], flying: ReadonlySet<number>): Flight[] {
  const all = asks(news).map(({ call, tries }) => ({ call, tries: tries.slice(-LEGS) }));
  const free = Math.max(0, LIGHTS - flying.size);
  const start = all.filter((f) => !flying.has(f.call));
  const drawn = new Set(free ? start.slice(-free) : []);
  return all.filter((f) => flying.has(f.call) || drawn.has(f));
}

export type Stop = { id: string; name: string; provider: string | null; account: string | null; login: string | null; count: number; others: number };
export type Link = { from: string; to: string };
export type Cast = { keys: Stop[]; models: Stop[]; logins: Stop[]; links: Link[]; hops: Link[]; at: (t: Try) => Hops };
export type Hops = { key: string; model: string; login: string };
export type Room = { keys: number; models: number; logins: number };

export const roomFor = (width: number): Room | null =>
  width >= 860 ? { keys: 5, models: 6, logins: 6 } : width >= 520 ? { keys: 4, models: 5, logins: 5 } : null;

const others = (column: string) => `${column}*`;
const keyId = (t: Try) => `k:${t.key ?? ''}`;
const modelId = (t: { provider: string; model: string }) => `m:${t.provider}/${t.model}`;
/** By account too: a name can pass from one login to another. */
export const loginId = (t: { provider: string; account: string | null; login: string | null }) =>
  `l:${t.provider}/${t.login ?? ''}\n${t.account ?? ''}`;

/**
 * Who stands on the map: the most used in each column, logins at rest before
 * others, in an order that does not follow the counts. The rest of a column
 * is one stop.
 */
export function cast(tries: Try[], rests: Rest[], room: Room): Cast {
  const column = (stops: Map<string, Stop>, first: ReadonlySet<string>, places: number, what: string) => {
    const ranked = [...stops.values()].sort(
      (a, b) => Number(first.has(b.id)) - Number(first.has(a.id)) || b.count - a.count || a.id.localeCompare(b.id),
    );
    const kept = ranked.length > places ? ranked.slice(0, places - 1) : ranked;
    const left = ranked.slice(kept.length);
    kept.sort((a, b) => a.id.localeCompare(b.id));
    if (!left.length) return kept;
    const count = left.reduce((n, s) => n + s.count, 0);
    return [
      ...kept,
      { id: others(what[0]), name: `${left.length} other ${what}s`, provider: null, account: null, login: null, count, others: left.length },
    ];
  };
  const [keys, models, logins] = [new Map<string, Stop>(), new Map<string, Stop>(), new Map<string, Stop>()];
  const add = (to: Map<string, Stop>, id: string, name: string, who: Partial<Pick<Stop, 'provider' | 'account' | 'login'>>, by = 1) => {
    const s = to.get(id);
    if (s) s.count += by;
    else to.set(id, { id, name, provider: null, account: null, login: null, ...who, count: by, others: 0 });
  };
  for (const t of tries) {
    add(models, modelId(t), t.model, { provider: t.provider });
    add(logins, loginId(t), t.login ?? 'No stored login', { provider: t.provider, account: t.account, login: t.login });
  }
  for (const a of asks(tries)) add(keys, keyId(a.tries[0]), a.key ?? 'A removed key', {});
  for (const r of rests) add(logins, loginId(r), r.login, { provider: r.provider, account: r.account, login: r.login }, 0);
  const shown = {
    keys: column(keys, new Set(), room.keys, 'key'),
    models: column(models, new Set(), room.models, 'model'),
    logins: column(logins, new Set(rests.map(loginId)), room.logins, 'login'),
  };
  const ids = new Set([...shown.keys, ...shown.models, ...shown.logins].map((s) => s.id));
  const stand = (id: string) => (ids.has(id) ? id : others(id[0]));
  const at = (t: Try): Hops => ({ key: stand(keyId(t)), model: stand(modelId(t)), login: stand(loginId(t)) });
  const [links, hops] = [new Map<string, Link>(), new Map<string, Link>()];
  for (const t of tries) {
    const p = at(t);
    links.set(`${p.key} ${p.model}`, { from: p.key, to: p.model });
    hops.set(`${p.model} ${p.login}`, { from: p.model, to: p.login });
  }
  return { ...shown, links: [...links.values()], hops: [...hops.values()], at };
}

export function trace(c: Cast, a: Ask) {
  const paths = a.tries.map(c.at);
  const stops = new Set(paths.flatMap((p) => [p.key, p.model, p.login]));
  const includes = (l: Link) => paths.some((p) =>
    (p.key === l.from && p.model === l.to) || (p.model === l.from && p.login === l.to));
  return { stops, includes };
}

export const TALL = 46;
const PITCH = 56;
export type Box = { x: number; y: number; w: number };
export type Plan = { width: number; height: number; boxes: Map<string, Box> };

/** Where each stop stands, every column centred on the longest. */
export function plan(c: Cast, width: number): Plan {
  const columns = [c.keys, c.models, c.logins];
  const height = Math.max(1, ...columns.map((s) => s.length)) * PITCH - (PITCH - TALL);
  const w = Math.round(width * (width < 860 ? 0.28 : 0.24));
  const boxes = new Map<string, Box>();
  columns.forEach((stops, i) => {
    const x = Math.round((i * (width - w)) / 2);
    const top = (height - (stops.length * PITCH - (PITCH - TALL))) / 2;
    stops.forEach((s, j) => boxes.set(s.id, { x, y: Math.round(top + j * PITCH), w }));
  });
  return { width: w, height, boxes };
}

function bend(a: Box, b: Box): string {
  const [x1, y1, x2, y2] = [a.x + a.w, a.y + TALL / 2, b.x, b.y + TALL / 2];
  const half = (x2 - x1) / 2;
  return `C${x1 + half} ${y1} ${x2 - half} ${y2} ${x2} ${y2}`;
}

/** The line between two stops, or none when either is not on the map. */
export function line(p: Plan, l: Link): string {
  const [a, b] = [p.boxes.get(l.from), p.boxes.get(l.to)];
  return a && b ? `M${a.x + a.w} ${a.y + TALL / 2}${bend(a, b)}` : '';
}

/** One way from the key to the login, under the model. */
export function way(p: Plan, h: Hops): string {
  const [k, m, l] = [p.boxes.get(h.key), p.boxes.get(h.model), p.boxes.get(h.login)];
  if (!k || !m || !l) return '';
  return `M${k.x + k.w} ${k.y + TALL / 2}${bend(k, m)}L${m.x + m.w} ${m.y + TALL / 2}${bend(m, l)}`;
}

export const WORDS: Record<Try['outcome'], string> = {
  ok: 'answered',
  refused: 'refused',
  failed: 'failed',
  canceled: 'given up by the client',
};

export function took(ms: number): string {
  if (ms < 9950) return `${(ms / 1000).toFixed(1)} s`;
  const s = Math.round(ms / 1000);
  return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${s % 60} s`;
}

/** A rest rounded up, so that it never reads as over while it lasts. */
export function restFor(ms: number): string {
  const s = Math.ceil(ms / 1000);
  if (s < 60) return `${s} s`;
  const m = Math.ceil(s / 60);
  if (m < 60) return `${m} min`;
  return `${Math.floor(m / 60)} h${m % 60 ? ` ${m % 60} min` : ''}`;
}

/** How long until the words of `restFor` change for any of these. */
export function nextTurn(left: number[]): number | null {
  const waits = left.filter((ms) => ms > 0).map((ms) => {
    const unit = ms < 60_000 ? 1000 : 60_000;
    return ms % unit || unit;
  });
  return waits.length ? Math.min(...waits) + 20 : null;
}
