import { For, Show, createEffect, createMemo, createSignal, on, onCleanup, onMount } from 'solid-js';
import { api } from '../api';
import { href } from '../route';
import { changes, gaps, now, store } from '../state';
import { remember, remembered } from '../storage';
import {
  LEGS,
  RECENT,
  WORDS,
  asks,
  cast,
  flights,
  fresh,
  line,
  loginId,
  merged,
  nextTurn,
  plan,
  reach,
  restFor,
  roomFor,
  since,
  stale,
  tally,
  took,
  way,
  type Ask,
  type Link,
  type Rest,
  type Stop,
  type TrafficAnswer,
  type Try,
} from '../traffic';
import { tightest } from '../windows';
import { ProviderIcon } from './ProviderIcon';

const FOLDED = 'remuda-live-folded';
const [folded, setFolded] = createSignal(remembered<boolean>(FOLDED) === true);
const clock = (ms: number) => new Date(ms).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit', second: '2-digit' });

const MARKS: Record<Try['outcome'], string> = {
  ok: 'M4.5 8.2l2.4 2.4 4.6-5',
  refused: 'M5.2 5.2l5.6 5.6M10.8 5.2l-5.6 5.6',
  failed: 'M8 4.6v4M8 11.2v.1',
  canceled: 'M4.8 8h6.4',
};

function Mark(props: { outcome: Try['outcome'] }) {
  return (
    <svg class={`live-mark ${props.outcome}`} viewBox="0 0 16 16" aria-hidden="true">
      <circle cx="8" cy="8" r="7" />
      <path d={MARKS[props.outcome]} />
    </svg>
  );
}

function Account(props: { ask: Ask }) {
  return (
    <li>
      <time>{clock(props.ask.last.at)}</time>
      <span>
        <b>{props.ask.key ?? 'A removed key'}</b>
        <For each={props.ask.tries}>
          {(t, i) => (
            <>
              {i() ? ', then ' : ' to '}
              {t.model} {t.login ? `on ${t.login}` : 'with no stored login'}:{' '}
              <span class="live-went">
                <Mark outcome={t.outcome} /> {WORDS[t.outcome]}
              </span>
            </>
          )}
        </For>
        {props.ask.last.movedOn ? ', trying another target' : ` after ${took(props.ask.tries.reduce((ms, t) => ms + t.ms, 0))}`}
      </span>
    </li>
  );
}

const gone: Stop = { id: '', name: '', provider: null, account: null, login: null, count: 0, others: 0 };
const nowhere = { x: 0, y: 0, w: 0 };

type Air = { stop: () => void; next: (tries: Try[]) => void; place: () => void };

export function Live() {
  let map: HTMLDivElement | undefined;
  let sky: HTMLDivElement | undefined;
  let root: HTMLDivElement | undefined;
  const [tries, setTries] = createSignal<Try[]>([]);
  const [rests, setRests] = createSignal<(Rest & { until: number })[]>([]);
  const [began, setBegan] = createSignal(0);
  const [ahead, setAhead] = createSignal(0);
  const [width, setWidth] = createSignal(0);
  const [beat, setBeat] = createSignal(0);
  const running = () => !!store.s?.proxy.running;

  const serverNow = () => now() + ahead();
  const recent = createMemo(() => since(tries(), serverNow() - RECENT));
  const all = createMemo(() => asks(recent()));
  const counts = createMemo(() => tally(all()));
  const resting = createMemo(() => {
    beat();
    rests();
    const at = performance.now();
    return rests()
      .map((r) => ({ ...r, ms: r.until - at }))
      .filter((r) => r.ms > 0);
  });
  const busy = () => recent().length > 0;
  const room = createMemo(() => {
    const r = roomFor(width());
    return r ? JSON.stringify(r) : '';
  });
  const sleepers = createMemo(resting, undefined, {
    equals: (a, b) => a.length === b.length && a.every((r, i) => loginId(r) === loginId(b[i]) && r.model === b[i].model),
  });
  const people = createMemo(() => (room() ? cast(recent(), sleepers(), JSON.parse(room())) : null));
  const stops = createMemo(() => new Map([people()].flatMap((c) => (c ? [...c.keys, ...c.models, ...c.logins] : [])).map((s) => [s.id, s])));
  const calls = createMemo(() => new Map(all().map((a) => [a.call, a])));
  const ground = createMemo(() => {
    const c = people();
    return c && plan(c, width());
  });
  const shown = () => busy() && !folded() && !!ground();

  createEffect(() => {
    const wait = nextTurn(resting().map((r) => r.ms));
    if (wait === null || document.hidden) return;
    const timer = setTimeout(() => setBeat(beat() + 1), wait);
    onCleanup(() => clearTimeout(timer));
  });

  const air = new Map<number, Air>();
  const land = () => {
    for (const a of [...air.values()]) a.stop();
    air.clear();
  };
  const calm = matchMedia('(prefers-reduced-motion: reduce)');

  function glow(id: string, tone: string, delay: number) {
    const stop = map?.querySelector(`[data-stop="${CSS.escape(id)}"] i`) as HTMLElement | null;
    if (!stop) return;
    stop.dataset.tone = tone;
    return stop.animate([{ opacity: 0 }, { opacity: 0.9, offset: 0.25 }, { opacity: 0 }], { duration: 900, delay, easing: 'ease-out' });
  }

  function fly(call: number, first: Try[], wait: number) {
    const light = document.createElement('div');
    light.className = 'live-light';
    sky!.append(light);
    const queue = [...first];
    const moves = new Set<Animation>();
    let current: Try | undefined;
    let over = false;
    const play = (a: Animation | undefined) => {
      if (!a) return Promise.resolve();
      moves.add(a);
      return a.finished.then(() => void moves.delete(a));
    };
    const shine = (id: string, tone: string, delay: number) => void play(glow(id, tone, delay)).catch(() => {});
    const place = () => {
      const [c, p] = [people(), ground()];
      if (current && c && p) light.style.offsetPath = `path("${way(p, c.at(current))}")`;
    };
    const stop = () => {
      over = true;
      for (const a of moves) a.cancel();
      light.remove();
      air.delete(call);
    };
    const leg = (back: boolean, delay = 0) =>
      play(
        light.animate(
          back
            ? [{ offsetDistance: '100%', opacity: 1 }, { offsetDistance: '6%', opacity: 1, offset: 0.92 }, { offsetDistance: '0%', opacity: 0 }]
            : [{ offsetDistance: '0%', opacity: 0 }, { offsetDistance: '6%', opacity: 1, offset: 0.12 }, { offsetDistance: '100%', opacity: 1 }],
          { duration: back ? 1300 : 1500, delay, easing: 'cubic-bezier(.45,.05,.35,1)', fill: 'both' },
        ),
      );
    const run = async () => {
      for (let delay = wait; (current = queue.shift()); delay = 0) {
        const c = people();
        if (!c || over) break;
        if (stale(current, Date.now() + ahead() + delay)) continue;
        const h = c.at(current);
        light.className = 'live-light';
        light.replaceChildren();
        place();
        shine(h.key, 'out', delay);
        shine(h.model, 'out', delay + 700);
        shine(h.login, 'out', delay + 1400);
        await leg(false, delay);
        light.classList.add(current.outcome);
        light.innerHTML = `<svg viewBox="0 0 16 16"><path d="${MARKS[current.outcome]}"/></svg>`;
        shine(h.login, current.outcome, 0);
        shine(h.model, current.outcome, 550);
        if (!current.movedOn) shine(h.key, current.outcome, 1150);
        await leg(true, 180);
      }
      light.remove();
      air.delete(call);
    };
    air.set(call, { stop, next: (more) => void queue.splice(0, queue.length, ...[...queue, ...more].slice(-LEGS)), place });
    run().catch(() => {});
  }

  function draw(news: Try[]) {
    if (!shown() || !sky || calm.matches) return;
    flights(news, new Set(air.keys())).forEach((f, i) => {
      const flying = air.get(f.call);
      if (flying) flying.next(f.tries);
      else fly(f.call, f.tries, i * 240);
    });
  }

  let watching = false;
  let asking = false;
  let again = false;
  let gap = gaps();
  async function look() {
    if (document.hidden || !running()) return;
    if (asking) return void (again = true);
    asking = true;
    if (gap !== gaps()) {
      gap = gaps();
      watching = false;
    }
    try {
      const held = tries();
      const last = held.length ? held[held.length - 1].n : 0;
      let answer = await api<TrafficAnswer>('/api/proxy/traffic', { after: last });
      const same = !began() || answer.since === began();
      if (!same && last) answer = await api<TrafficAnswer>('/api/proxy/traffic', { after: 0 });
      const at = performance.now();
      const live = fresh(answer.tries, same ? last : 0, answer.now, watching && !document.hidden);
      setBegan(answer.since);
      setAhead(answer.now - Date.now());
      setRests(answer.rests.map((r) => ({ ...r, until: at + r.ms })));
      setTries(merged(held, answer.tries, same));
      watching = true;
      draw(live);
    } catch {
      watching = false;
    } finally {
      asking = false;
      if (again) {
        again = false;
        void look();
      }
    }
  }

  createEffect(on([changes, running], () => void look()));
  createEffect(on(ground, () => air.forEach((a) => a.place()), { defer: true }));
  createEffect(on(shown, (s) => s || land(), { defer: true }));
  onMount(() => {
    const seen = () => {
      if (document.hidden) {
        watching = false;
        land();
      } else {
        setBeat(beat() + 1);
        void look();
      }
    };
    const still = () => calm.matches && land();
    const size = new ResizeObserver(([e]) => setWidth(Math.round(e.contentRect.width)));
    size.observe(root!);
    document.addEventListener('visibilitychange', seen);
    calm.addEventListener('change', still);
    onCleanup(() => {
      land();
      size.disconnect();
      document.removeEventListener('visibilitychange', seen);
      calm.removeEventListener('change', still);
    });
  });

  const said = () => {
    const c = counts();
    const parts = (['ok', 'refused', 'failed', 'canceled'] as const).filter((o) => c[o]).map((o) => `${c[o]} ${WORDS[o]}`);
    if (c.moving) parts.push(`${c.moving} trying another target`);
    const more = c.elsewhere ? ` ${c.elsewhere} ${c.elsewhere === 1 ? 'was' : 'were'} sent to another target after a refusal.` : '';
    return `${c.asks} ${c.asks === 1 ? 'request' : 'requests'} ${reach(tries(), began(), serverNow(), clock)}: ${parts.join(', ')}.${more}`;
  };
  const quota = (s: Stop) => {
    const c = store.s!.credentials.find((c) => c.provider === s.provider && c.name === s.login && (c.accountId ?? null) === s.account);
    return c ? tightest(store.s!, c) : null;
  };
  const restOf = (s: Stop) => resting().filter((r) => loginId(r) === s.id);
  const asleep = (l: Link) => sleepers().some((r) => l.from === `m:${r.provider}/${r.model}` && l.to === loginId(r));
  const under = (s: Stop) => {
    if (s.others || s.id[0] !== 'l') return `${s.count} ${s.id[0] === 'k' ? (s.count === 1 ? 'request' : 'requests') : s.count === 1 ? 'try' : 'tries'}`;
    const [r] = restOf(s).sort((a, b) => b.ms - a.ms);
    if (r) return `At rest ${restFor(r.ms)} for ${r.model}`;
    return quota(s)?.title ?? 'No quota figures';
  };

  return (
    <div ref={root}>
      <Show when={running() && began()}>
        <section class="live" aria-label="Requests through the API proxy">
        <Show
          when={busy()}
          fallback={
            <p class="live-note">API proxy: no request ended {reach(tries(), began(), serverNow(), clock)}.</p>
          }
        >
          <header class="live-head">
            <h2>
              <a href={href({ page: 'proxy' })}>API proxy</a>
            </h2>
            <p>{said()}</p>
            <button
              class="linkish"
              aria-expanded={!folded()}
              aria-controls="live-body"
              onClick={() => {
                setFolded(!folded());
                remember(FOLDED, folded());
              }}
            >
              {folded() ? 'Show' : 'Hide'}
            </button>
          </header>
          <div id="live-body" hidden={folded()}>
            <Show when={shown() && ground()}>
              {(p) => (
                <div class="live-map" ref={map} style={{ height: `${p().height}px` }} aria-hidden="true">
                  <svg class="live-lines" width={width()} height={p().height}>
                    <For each={[...people()!.links, ...people()!.hops]}>
                      {(l) => <path d={line(p(), l)} classList={{ asleep: asleep(l) }} />}
                    </For>
                  </svg>
                  <div class="live-sky" ref={sky} />
                  <For each={[...stops().keys()]}>
                    {(id) => {
                      const s = () => stops().get(id) ?? gone;
                      const box = () => p().boxes.get(id) ?? nowhere;
                      return (
                        <div
                          class="live-stop"
                          classList={{ lump: s().others > 0, resting: restOf(s()).length > 0 }}
                          data-stop={id}
                          title={s().name}
                          style={{ transform: `translate(${box().x}px, ${box().y}px)`, width: `${box().w}px` }}
                        >
                          <i />
                          <Show when={s().provider}>{(provider) => <ProviderIcon provider={provider()} />}</Show>
                          <span>
                            <b>{s().name}</b>
                            <Show when={quota(s())}>{(w) => <em>{Math.round(w().usedPercent)}%</em>}</Show>
                            <small>{under(s())}</small>
                          </span>
                        </div>
                      );
                    }}
                  </For>
                </div>
              )}
            </Show>
            <ol class="live-latest" classList={{ alone: !ground() }}>
              <For each={[...calls().keys()].slice(ground() ? -2 : -3).reverse()}>
                {(call) => <Show when={calls().get(call)}>{(a) => <Account ask={a()} />}</Show>}
              </For>
            </ol>
          </div>
        </Show>
        <Show when={busy() ? !folded() : resting().length}>
          <p class="live-note">
            <For each={resting().slice(0, 3)}>
              {(r) => (
                <span>
                  {r.login} is at rest for {r.model} after a refusal, {restFor(r.ms)} more.{' '}
                </span>
              )}
            </For>
            {resting().length > 3 ? `So are ${resting().length - 3} more. ` : ''}
            {busy()
              ? 'Requests show here once they have ended, and only those sent through the API proxy. A CLI that talks to its provider itself does not.'
              : ''}
          </p>
        </Show>
        </section>
      </Show>
    </div>
  );
}
