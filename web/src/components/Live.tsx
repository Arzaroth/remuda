import { For, Show, createEffect, createMemo, createSignal, on, onCleanup, onMount } from 'solid-js';
import { api } from '../api';
import { href } from '../route';
import { changes, gaps, now, store } from '../state';
import { remember, remembered } from '../storage';
import {
  LEGS,
  RECENT,
  TALL,
  WORDS,
  asks,
  cast,
  flights,
  fresh,
  line,
  loginId,
  lookout,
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
  trace,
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
    <>
      <time>{clock(props.ask.last.at)}</time>
      <span class="live-route">
        <b>{props.ask.key ?? 'A removed key'}</b>
        <For each={props.ask.tries}>
          {(t, i) => (
            <>
              <span class="sr">{i() ? 'then' : 'to'}</span>
              <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M2 8h12m-5-5 5 5-5 5" /></svg>
              <span>{t.model} <span class="live-on">on</span> {t.login ?? 'no stored login'}</span>
              <span class={`live-went ${t.outcome}`}>
                <Mark outcome={t.outcome} /> {WORDS[t.outcome]}
              </span>
            </>
          )}
        </For>
      </span>
      <span class="live-duration">
        {props.ask.last.movedOn ? 'Trying another target' : took(props.ask.tries.reduce((ms, t) => ms + t.ms, 0))}
      </span>
    </>
  );
}

const gone: Stop = { id: '', name: '', provider: null, account: null, login: null, count: 0, others: 0 };
const nowhere = { x: 0, y: 0, w: 0 };

type Air = { stop: () => void; next: (tries: Try[]) => void; place: () => void };

export function Live() {
  let map: HTMLDivElement | undefined;
  let sky: HTMLDivElement | undefined;
  let trails: SVGGElement | undefined;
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
  const inset = 18;
  const mapWidth = () => width() - inset * 2;
  const ground = createMemo(() => {
    const c = people();
    return c && plan(c, mapWidth());
  });
  const [picked, setPicked] = createSignal<number | null>(null);
  const [hovered, setHovered] = createSignal<number | null>(null);
  const latest = createMemo(() => [...calls().keys()].slice(ground() ? -2 : -3).reverse());
  const traced = createMemo(() => {
    const call = hovered() ?? picked();
    const a = call !== null && calls().get(call);
    const c = people();
    return a && c ? trace(c, a) : null;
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
    const trail = document.createElementNS('http://www.w3.org/2000/svg', 'path');
    trail.setAttribute('pathLength', '100');
    trails!.append(trail);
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
      if (!current || !c || !p) return;
      const path = way(p, c.at(current));
      light.style.offsetPath = `path("${path}")`;
      trail.setAttribute('d', path);
    };
    const stop = (cancel = true) => {
      if (over) return;
      over = true;
      if (cancel) for (const a of moves) a.cancel();
      trail.remove();
      light.remove();
      air.delete(call);
    };
    const leg = (back: boolean, delay = 0) => {
      const timing: KeyframeAnimationOptions = {
        duration: back ? 1300 : 1500, delay, easing: 'cubic-bezier(.38,.12,.42,1)', fill: 'both',
      };
      trail.setAttribute('class', back ? current!.outcome : 'out');
      const tail = trail.animate([
        { strokeDashoffset: back ? -100 : 16, opacity: 0 },
        { opacity: 1, offset: .18 },
        { opacity: 1, offset: .8 },
        { strokeDashoffset: back ? 0 : -84, opacity: 0 },
      ], timing);
      const head = light.animate(
        back
          ? [{ offsetDistance: '100%', opacity: 1 }, { offsetDistance: '6%', opacity: 1, offset: 0.94 }, { offsetDistance: '0%', opacity: 0 }]
          : [{ offsetDistance: '0%', opacity: 0 }, { offsetDistance: '6%', opacity: 1, offset: 0.06 }, { offsetDistance: '100%', opacity: 1 }],
        timing,
      );
      return Promise.all([play(head), play(tail)]);
    };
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
    };
    air.set(call, { stop, next: (more) => void queue.splice(0, queue.length, ...[...queue, ...more].slice(-LEGS)), place });
    run().then(() => stop(false), () => stop());
  }

  function draw(news: Try[]) {
    if (!shown() || !sky || !trails || calm.matches) return;
    flights(news, new Set(air.keys())).forEach((f, i) => {
      const flying = air.get(f.call);
      if (flying) flying.next(f.tries);
      else fly(f.call, f.tries, i * 240);
    });
  }

  const sight = lookout();
  let asking = false;
  let again = false;
  async function look() {
    if (document.hidden || !running()) return;
    if (asking) return void (again = true);
    asking = true;
    const mine = sight.ask();
    try {
      const held = tries();
      const last = held.length ? held[held.length - 1].n : 0;
      let answer = await api<TrafficAnswer>('/api/proxy/traffic', { after: last });
      const same = !began() || answer.since === began();
      if (!same && last) answer = await api<TrafficAnswer>('/api/proxy/traffic', { after: 0 });
      const at = performance.now();
      const live = fresh(answer.tries, same ? last : 0, answer.now, mine.draws() && !document.hidden);
      if (!same) {
        land();
        setPicked(null);
        setHovered(null);
      }
      setBegan(answer.since);
      setAhead(answer.now - Date.now());
      setRests(answer.rests.map((r) => ({ ...r, until: at + r.ms })));
      setTries(merged(held, answer.tries, same));
      mine.done();
      draw(live);
    } catch {
      sight.lose();
    } finally {
      asking = false;
      if (again) {
        again = false;
        void look();
      }
    }
  }

  createEffect(on(gaps, sight.lose, { defer: true }));
  createEffect(on([changes, running], () => void look()));
  createEffect(on(ground, () => air.forEach((a) => a.place()), { defer: true }));
  createEffect(() => {
    if (!shown()) land();
    const visible = shown() ? latest() : [];
    setPicked((id) => id !== null && visible.includes(id) ? id : null);
    setHovered((id) => id !== null && visible.includes(id) ? id : null);
  });
  onMount(() => {
    const seen = () => {
      if (document.hidden) {
        sight.lose();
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
        <section class="live" classList={{ busy: busy() }} aria-label="Requests through the API proxy">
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
            <p><b>{counts().asks}</b> {counts().asks === 1 ? 'request' : 'requests'} {reach(tries(), began(), serverNow(), clock)}</p>
            <div class="live-counts">
              <For each={['ok', 'refused', 'failed', 'canceled'] as const}>
                {(o) => (
                  <Show when={counts()[o]}>
                    <span><Mark outcome={o} /> {counts()[o]} {WORDS[o]}</span>
                  </Show>
                )}
              </For>
              <Show when={counts().moving}><span>{counts().moving} trying another target</span></Show>
              <Show when={counts().elsewhere}><span>{counts().elsewhere} rerouted after refusal</span></Show>
            </div>
            <button
              class="live-fold"
              aria-expanded={!folded()}
              aria-controls="live-body"
              onClick={() => {
                setFolded(!folded());
                remember(FOLDED, folded());
              }}
            >
              {folded() ? 'Show' : 'Hide'}
              <svg viewBox="0 0 16 16" aria-hidden="true"><path d="m3 6 5 5 5-5" /></svg>
            </button>
          </header>
          <div id="live-body" hidden={folded()}>
            <Show when={shown() && ground()}>
              {(p) => (
                <div class="live-field" aria-hidden="true" style={{ padding: `14px ${inset}px 20px` }}>
                  <div class="live-columns" style={{ 'grid-template-columns': `repeat(3, ${p().width}px)` }}>
                    <span>API key</span><span>Model</span><span>Login</span>
                  </div>
                  <div class="live-map" classList={{ tracing: !!traced() }} ref={map} style={{ height: `${p().height}px`, '--stop-height': `${TALL}px` }}>
                    <svg class="live-lines" width={mapWidth()} height={p().height}>
                      <For each={[...people()!.links, ...people()!.hops]}>
                        {(l) => <path d={line(p(), l)} classList={{ asleep: asleep(l), traced: traced()?.includes(l) }} />}
                      </For>
                      <g class="live-trails" ref={trails} />
                    </svg>
                    <div class="live-sky" ref={sky} />
                    <For each={[...stops().keys()]}>
                      {(id) => {
                        const s = () => stops().get(id) ?? gone;
                        const box = () => p().boxes.get(id) ?? nowhere;
                        return (
                          <div
                            class="live-stop"
                            classList={{ lump: s().others > 0, resting: restOf(s()).length > 0, traced: traced()?.stops.has(id) }}
                            data-stop={id}
                            title={s().name}
                            style={{ transform: `translate(${box().x}px, ${box().y}px)`, width: `${box().w}px` }}
                          >
                            <i />
                            <Show when={id.startsWith('k')}>
                              <svg class="live-key" viewBox="0 0 20 20">
                                <path d="M9 10a5 5 0 1 1 2 2l-2 2H7v2H5v2H2v-3z" />
                                <circle cx="14" cy="6" r="1" />
                              </svg>
                            </Show>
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
                </div>
              )}
            </Show>
            <ol class="live-latest" classList={{ alone: !ground() }}>
              <For each={latest()}>
                {(call) => (
                  <li>
                    <Show when={calls().get(call)}>
                      {(a) => (
                        <Show when={ground()} fallback={<div class="live-row"><Account ask={a()} /></div>}>
                          <button
                            class="live-row"
                            aria-pressed={picked() === call}
                            title="Highlight this route"
                            onPointerEnter={(e) => e.pointerType === 'mouse' && setHovered(call)}
                            onPointerLeave={() => setHovered(null)}
                            onClick={() => {
                              setHovered(null);
                              setPicked(picked() === call ? null : call);
                            }}
                            onKeyDown={(e) => {
                              if (e.key === 'Escape') {
                                setHovered(null);
                                setPicked(null);
                              }
                            }}
                          >
                            <span class="sr">Highlight route</span>
                            <Account ask={a()} />
                          </button>
                        </Show>
                      )}
                    </Show>
                  </li>
                )}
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
            <Show when={busy()}>
              Routes appear after each attempt ends. Direct CLI traffic is excluded.
              <Show when={ground()}> Select a request to highlight its route.</Show>
            </Show>
          </p>
        </Show>
        </section>
      </Show>
    </div>
  );
}
