import { createEffect, createMemo, createSignal, For, onCleanup, onMount, Show } from 'solid-js';
import { brand } from '../brand';
import { DAY, HOUR } from '../format';
import { act, now, store } from '../state';
import { remember, remembered } from '../storage';
import { go } from '../route';
import { burn, capacity, hourAfter, inspectionTimes, knownFrom, localReset, logins, offerAt, pick, project, recorded, remaining, resetProvider, shares, steady, usual, weekly, withHistory, type Login, type Point, type Refill } from '../quota';
import { inUse } from '../windows';
import { weighted, Weighting, windows } from './Strip';
import { Chips } from './Chips';
import { ProviderIcon } from './ProviderIcon';

type View = 'remaining' | 'drain';
type Pace = 'usual' | 1 | 3 | 6;
type Prefs = { view: View; pace: Pace; future: number; windows: Record<string, string> };

const DEFAULTS: Prefs = { view: 'remaining', pace: 'usual', future: 1, windows: {} };
const RECENT = 3;
const SPAN = 14;
const LEAD = 3;

const FUTURES = [
  [1, 'Same as now'],
  [0.5, 'Half'],
  [2, 'Double'],
  [0, 'None'],
] as const;

const pct = (v: number) => `${Math.round(v)}%`;
const days = (d: number) => (d < 1.5 ? 'a day on record' : `${Math.round(d)} days on record`);
const rate = (v: number) => `${v >= 10 ? Math.round(v) : v.toFixed(1)}%/h`;
const factor = (w: number) => `×${w >= 0.995 ? 1 : w.toFixed(2)}`;
const dayFrom = (ms: number, days: number) => {
  const d = new Date(ms);
  d.setDate(d.getDate() + days);
  return d.setHours(0, 0, 0, 0);
};
const shortDay = (ms: number) => new Date(ms).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
const when = (ms: number) => {
  const d = new Date(ms);
  return `${d.toLocaleDateString(undefined, { weekday: 'short' })} ${d.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' })}`;
};

function niceMax(max: number): number {
  if (max <= 0) return 1;
  const step = 10 ** Math.floor(Math.log10(max));
  for (const m of [1, 2, 2.5, 5, 10]) if (m * step >= max) return m * step;
  return 10 * step;
}

const H = 300;
const PAD = { top: 26, right: 16, bottom: 36, left: 52 };

function steps(points: Point[], x: (t: number) => number, y: (v: number) => number): string {
  return points.map(([t, v], i) => `${i ? 'L' : 'M'}${x(t).toFixed(1)} ${y(v).toFixed(1)}`).join(' ');
}

function held(points: Point[]): Point[] {
  return points.flatMap((p, i) => (i ? [[p[0], points[i - 1][1]] as Point, p] : [p]));
}

function valueAt(points: Point[], t: number): number | null {
  let v: number | null = null;
  for (let i = 0; i < points.length; i++) {
    const [at, value] = points[i];
    if (at > t) {
      if (i === 0) return null;
      const [a0, v0] = points[i - 1];
      return at === a0 ? value : v0 + ((value - v0) * (t - a0)) / (at - a0);
    }
    v = value;
  }
  return v;
}

function PoolChart(props: {
  from: number;
  to: number;
  now: number;
  max: number;
  was: Point[];
  ahead: Point[];
  alt?: Point[];
  step: boolean;
  refills: Refill[];
  color: string;
  format: (v: number) => string;
  label: string;
}) {
  const [w, setW] = createSignal(720);
  const [hover, setHover] = createSignal<number | null>(null);
  let figure!: HTMLElement;
  let svg!: SVGSVGElement;
  onMount(() => {
    const seen = new ResizeObserver(([e]) => setW(Math.max(280, Math.round(e.contentRect.width))));
    seen.observe(figure);
    const outside = (e: PointerEvent) => {
      if (!figure.contains(e.target as Node)) setHover(null);
    };
    document.addEventListener('pointerdown', outside);
    onCleanup(() => {
      seen.disconnect();
      document.removeEventListener('pointerdown', outside);
    });
  });
  const plotW = () => w() - PAD.left - PAD.right;
  const plotH = H - PAD.top - PAD.bottom;
  const x = (t: number) => PAD.left + ((t - props.from) / (props.to - props.from)) * plotW();
  const y = (v: number) => PAD.top + plotH - (Math.max(0, v) / props.max) * plotH;
  const was = createMemo(() => (props.step ? held(props.was) : props.was));
  const area = (ps: Point[]) =>
    ps.length > 1 ? `${steps(ps, x, y)} L${x(ps.at(-1)![0]).toFixed(1)} ${y(0)} L${x(ps[0][0]).toFixed(1)} ${y(0)} Z` : '';
  const clip = `pool-${Math.random().toString(36).slice(2)}`;
  const days = createMemo(() => {
    const out: number[] = [];
    for (let d = props.from; d < props.to; d = dayFrom(d, 1)) out.push(d);
    return out;
  });
  const every = () => Math.max(1, Math.ceil(days().length / Math.max(1, Math.floor(plotW() / 56))));
  const labels = createMemo(() => {
    const placed: { at: number; x: number; gain: number }[] = [];
    for (const r of props.refills) {
      if (r.at < props.from || r.at > props.to || r.gain < 0.5) continue;
      const at = x(r.at);
      if (at - (placed.at(-1)?.x ?? -Infinity) >= 40) placed.push({ at: r.at, x: at, gain: r.gain });
    }
    return placed;
  });
  const top = (at: number) => {
    const v = valueAt([...props.was, ...props.ahead], at);
    return v === null ? PAD.top : y(v);
  };
  const move = (e: PointerEvent) => {
    const box = svg.getBoundingClientRect();
    const at = props.from + (((e.clientX - box.left) / box.width) * w() - PAD.left) / plotW() * (props.to - props.from);
    setHover(at < props.from || at > props.to ? null : at);
  };
  const times = createMemo(() => inspectionTimes(props.from, props.to, props.now, props.refills));
  const cursor = () => {
    const t = hover();
    return t !== null && t >= props.from && t <= props.to ? t : null;
  };
  const index = createMemo(() => {
    const target = cursor() ?? props.now;
    const i = times().findIndex((at) => at >= target);
    return i < 0 ? times().length - 1 : i;
  });
  const reading = createMemo(() => {
    const at = cursor() ?? times()[index()];
    const past = at <= props.now;
    const v = valueAt(past ? was() : props.ahead, at);
    const alt = !past && props.alt ? valueAt(props.alt, at) : null;
    const time = `${shortDay(at)}, ${when(at)}`;
    const label = past ? 'Recorded' : 'Projected';
    const value = v === null ? 'No data' : props.format(v);
    return { at, time, label, value, v, alt };
  });
  const readout = () => {
    const r = reading();
    return `${r.time}, ${r.label} ${r.value}` + (r.alt === null ? '' : `, recent pace ${props.format(r.alt)}`);
  };
  return (
    <figure class="chart pool-chart inspectable" ref={figure}>
      <input
        class="sr"
        type="range"
        min="0"
        max={times().length - 1}
        value={index()}
        aria-label={props.label}
        aria-valuetext={readout()}
        onFocus={() => setHover(times()[index()])}
        onBlur={() => setHover(null)}
        onInput={(e) => setHover(times()[e.currentTarget.valueAsNumber])}
        onKeyDown={(e) => e.key === 'Escape' && setHover(null)}
      />
      <svg
        ref={svg}
        viewBox={`0 0 ${w()} ${H}`}
        height={H}
        role="img"
        aria-label={props.label}
        onPointerDown={move}
        onPointerMove={move}
        onPointerCancel={() => setHover(null)}
        onPointerLeave={(e) => e.pointerType === 'mouse' && setHover(null)}
      >
        <defs>
          <clipPath id={clip}>
            <rect x={PAD.left} y={0} width={plotW()} height={PAD.top + plotH} />
          </clipPath>
          <linearGradient id={`${clip}-fill`} x1="0" x2="0" y1="0" y2="1">
            <stop offset="0" stop-color={props.color} stop-opacity="0.22" />
            <stop offset="1" stop-color={props.color} stop-opacity="0.02" />
          </linearGradient>
        </defs>
        <Show when={props.ahead.length && props.now < props.to}>
          <rect class="pool-future" x={x(Math.max(props.from, props.now))} y={PAD.top}
            width={x(props.to) - x(Math.max(props.from, props.now))} height={plotH} />
        </Show>
        <For each={[0, 0.5, 1]}>
          {(f) => (
            <>
              <line class="grid" x1={PAD.left} x2={w() - PAD.right} y1={y(f * props.max)} y2={y(f * props.max)} />
              <text class="axis" x={PAD.left - 8} y={y(f * props.max) + 4} text-anchor="end">
                {props.format(f * props.max)}
              </text>
            </>
          )}
        </For>
        <For each={days()}>
          {(d, i) => (
            <>
              <line class="grid faint" x1={x(d)} x2={x(d)} y1={PAD.top} y2={PAD.top + plotH} />
              <Show when={i() % every() === 0}>
                <text class="axis" x={x((d + dayFrom(d, 1)) / 2)} y={H - 20} text-anchor="middle">
                  {new Date(d).toLocaleDateString(undefined, { weekday: 'short' })}
                </text>
                <text class="axis" x={x((d + dayFrom(d, 1)) / 2)} y={H - 6} text-anchor="middle">
                  {new Date(d).getDate()}
                </text>
              </Show>
            </>
          )}
        </For>
        <g clip-path={`url(#${clip})`}>
          <path class="pool-area" d={area(was())} style={{ fill: `url(#${clip}-fill)` }} />
          <path class="pool-area ahead" d={area(props.ahead)} style={{ fill: `url(#${clip}-fill)` }} />
          <path class="line" d={steps(was(), x, y)} style={{ stroke: props.color }} />
          <path class="line ahead" d={steps(props.ahead, x, y)} style={{ stroke: props.color }} />
          <Show when={props.alt?.length}>
            <path class="line alt" d={steps(props.alt!, x, y)} style={{ stroke: props.color }} />
          </Show>
        </g>
        <Show when={props.now >= props.from && props.now <= props.to}>
          <line class="now" x1={x(props.now)} x2={x(props.now)} y1={PAD.top - 8} y2={PAD.top + plotH} />
          <text class="axis" x={x(props.now)} y={PAD.top - 12} text-anchor="middle">
            Now
          </text>
          <Show when={props.ahead.length}>
            <circle class="pool-halo" cx={x(props.now)} cy={y(props.ahead[0][1])} r="10" />
            <circle class="now-dot" cx={x(props.now)} cy={y(props.ahead[0][1])} r="5" style={{ fill: props.color }} />
          </Show>
        </Show>
        <For each={labels()}>
          {(l) => (
            <text class="refill" x={l.x} y={top(l.at) - 8} text-anchor="middle">
              +{pct(l.gain)}
            </text>
          )}
        </For>
        <Show when={cursor() !== null}>
          <line class="cross" x1={x(reading().at)} x2={x(reading().at)} y1={PAD.top} y2={PAD.top + plotH} />
          <Show when={reading().v !== null}>
            <circle class="now-dot" cx={x(reading().at)} cy={y(reading().v!)} r="5" fill={props.color} />
          </Show>
        </Show>
      </svg>
      <Show when={cursor() !== null}>
        <div class="chart-tip" aria-hidden="true" style={{
          left: x(reading().at) < w() / 2 ? `min(${x(reading().at) + 12}px, 100% - var(--tip))` : 'auto',
          right: x(reading().at) >= w() / 2 ? `min(${w() - x(reading().at) + 12}px, 100% - var(--tip))` : 'auto',
        }}>
          <b>{reading().time}</b>
          <span class="tip-row"><i />{reading().label}<em>{reading().value}</em></span>
          <Show when={reading().alt !== null}>
            <span class="tip-row"><i class="recent" />Last {RECENT}h pace<em>{props.format(reading().alt!)}</em></span>
          </Show>
        </div>
      </Show>
    </figure>
  );
}

function Fig(props: { label: string; value: string; note: string; fraction?: number; risk?: boolean }) {
  return (
    <div class="pool-fig" classList={{ lead: props.fraction != null, risk: props.risk }}>
      <dt>{props.label}</dt>
      <dd class="fig-value" title={props.value}>
        {props.value}
      </dd>
      <Show when={props.fraction != null}>
        <dd class="pool-dial" aria-hidden="true">
          <svg viewBox="0 0 64 64">
            <circle cx="32" cy="32" r="26" />
            <circle class="dial-fill" cx="32" cy="32" r="26" pathLength="100" stroke-dasharray="100" stroke-dashoffset={100 * (1 - props.fraction!)} />
          </svg>
        </dd>
      </Show>
      <dd class="fig-note">
        {props.note}
      </dd>
    </div>
  );
}

function PlannedResets(props: { id: string | null }) {
  const [picked, setPicked] = createSignal<string | undefined>('');
  const providers = () => inUse(store.s!);
  const provider = () => props.id || resetProvider(
    providers().map((p) => p.id), picked(), providers().find((p) => windows(p.id).length)?.id,
  );
  createEffect(() => {
    if (picked() && !provider()) setPicked(undefined);
  });
  const [busy, setBusy] = createSignal(false);
  const plans = () => (store.s?.plannedResets ?? []).filter((p) => (!props.id || p.provider === props.id) && p.at > now() - HOUR);
  const logins = () => store.s?.credentials.filter((c) => c.provider === provider()) ?? [];
  const durations = () => [...new Set([300, 10080, ...windows(provider() ?? '').flatMap((w) => w.parts.map((p) => p.window.minutes ?? 0))])].filter(Boolean);
  async function send(body: unknown) {
    setBusy(true);
    try {
      return await act('/api/planned-resets', body);
    } finally {
      setBusy(false);
    }
  }
  async function save(form: HTMLFormElement) {
    if (!provider()) return;
    const data = new FormData(form);
    const input = form.elements.namedItem('at') as HTMLInputElement;
    const at = localReset(input.value);
    if (!at) {
      input.setCustomValidity('Choose a time that exists in your local time zone.');
      input.reportValidity();
      return;
    }
    if (await send({ action: 'plan', provider: provider(), at, login: data.get('login') || null, window: data.get('window') || null })) {
      form.closest('details')?.removeAttribute('open');
    }
  }
  return (
    <section class="reset-plans" aria-label="Planned resets">
      <details>
        <summary class="chip">Plan a reset</summary>
        <form onSubmit={(e) => { e.preventDefault(); void save(e.currentTarget); }}>
          <Show when={!props.id}>
            <label>CLI
              <select required value={provider() ?? ''} onChange={(e) => setPicked(e.currentTarget.value)}>
                <Show when={!provider()}><option value="" selected disabled>Choose a CLI</option></Show>
                <For each={providers()}>{(p) => <option value={p.id} selected={p.id === provider()}>{p.name}</option>}</For>
              </select>
            </label>
          </Show>
          <Show when={provider()} keyed>{(_id) => <>
            <label>Login
              <select name="login">
                <option value="">All logins</option>
                <For each={logins()}>{(c) => <option value={c.name}>{c.name}</option>}</For>
              </select>
            </label>
            <label>Window
              <select name="window">
                <option value="">All windows</option>
                <For each={durations()}>{(m) => <option value={m}>{m === 300 ? '5 hours' : m === 10080 ? 'Weekly' : m + ' minutes'}</option>}</For>
              </select>
            </label>
          </>}</Show>
          <label class="reset-time">Reset time ({Intl.DateTimeFormat().resolvedOptions().timeZone})
            <input name="at" type="datetime-local" required onInput={(e) => e.currentTarget.setCustomValidity('')} />
          </label>
          <button type="submit" class="btn go" disabled={busy() || !provider()}>Save reset</button>
          <p>Changes the forecast only. Available quota updates when the provider resets it.</p>
        </form>
      </details>
      <Show when={store.s?.planError}><p role="alert">{store.s?.planError}</p></Show>
      <For each={plans()}>{(p) => (
        <div class="pool-tools">
          <strong>{p.at > now() ? 'Planned' : 'Awaiting reset confirmation'}</strong>
          <span>{p.provider} · {p.login ?? 'All logins'} · {p.minutes ? p.minutes + ' min' : 'All windows'}</span>
          <time dateTime={new Date(p.at).toISOString()}>{new Date(p.at).toLocaleString()}</time>
          <button class="btn" disabled={busy()} onClick={() => send({ action: 'cancel', id: p.id })}>Cancel reset</button>
        </div>
      )}</For>
    </section>
  );
}

function Pool(props: { id: string; name: string; prefs: Prefs; offset: number; setPrefs: (p: Partial<Prefs>) => void }) {
  const all = () => windows(props.id);
  const c = createMemo(() => pick(all(), props.prefs.windows[props.id]));
  const t = () => now();
  const ls = createMemo((): Login[] => (c() ? logins(c()!, t(), store.s?.usage?.updatedAt ?? null) : []));
  const from = () => dayFrom(t(), props.offset * 7 - LEAD);
  const to = () => dayFrom(from(), SPAN);
  const isUsual = () => props.prefs.pace === 'usual';
  const hours = () => (props.prefs.pace === 'usual' ? RECENT : props.prefs.pace);
  const history = createMemo(() => ls().map(withHistory));
  const spent = () => burn(history(), t(), hours(), offers());
  const offers = () => store.s?.shown?.[props.id]?.offers ?? [];
  const week = createMemo(() => usual(ls(), t(), offers()));
  const horizon = () => Math.max(to(), t() + 7 * DAY);
  const pace = createMemo(() => {
    const f = props.prefs.future;
    if (!isUsual()) return spent() === null ? null : steady(spent()! * f, t(), offers());
    const w = week();
    if (!w) return null;
    return weekly(w.slots.map((v) => v * f), offers());
  });
  const ahead = createMemo(() => project(ls(), t(), pace() ?? steady(0, t(), []), horizon()));
  const alt = createMemo(() => (isUsual() && spent() !== null ? project(ls(), t(), steady(spent()! * props.prefs.future, t(), offers()), horizon()).points : []));
  const drainAhead = createMemo((): Point[] => {
    const p = pace();
    if (p === null) return [];
    const out: Point[] = [];
    const end = Math.max(to(), t());
    for (let at = t(); at < end; ) {
      const next = Math.min(end, hourAfter(at), p.until(at));
      out.push([at, p.at(at)], [next, p.at(at)]);
      at = next;
    }
    return out;
  });
  const was = createMemo(() => recorded(history()));
  const drain = createMemo((): Point[] => {
    if (!ls().length) return [];
    const out: Point[] = [];
    for (let at = Math.max(knownFrom(history()), from()); at <= t(); at += HOUR) {
      const r = burn(history(), at, hours(), offers());
      if (r !== null) out.push([at, r]);
    }
    const last = burn(history(), t(), hours(), offers());
    if (last !== null) out.push([t(), last]);
    return out;
  });
  const next = () => ahead().refills.find((r) => r.at > t());
  const each = createMemo(() => {
    const all = shares(history(), t(), hours(), isUsual() ? week() : null, offers());
    return isUsual() && !week() ? all.map((s) => ({ ...s, own: null, pooled: null, empty: null })) : all;
  });
  const noPace = () => (isUsual() ? 'under a day on record' : 'no burn yet');
  const cap = () => capacity(ls());
  return (
    <section class="u-card pool" style={{ '--brand': brand(props.id) }}>
      <header class="pool-head">
        <h3 class="u-plan">
          <ProviderIcon provider={props.id} size={20} />
          <span>{props.name}</span>
          <small class="u-sub">
            {ls().length} {ls().length === 1 ? 'login' : 'logins'}
            <Show when={c() && all().length < 2}> · {c()!.title}</Show>
          </small>
        </h3>
        <div class="pool-tools">
          <Weighting id={props.id} />
          <Show when={c() && weighted(props.id) && !c()!.weighted}>
            <small class="u-sub" title="TokenGauge has no plan weights for this window, so its figures count each login once">
              each login once here
            </small>
          </Show>
          <Show when={all().length > 1}>
            <label class="u-select">
              <span class="sr">Window</span>
              <select
                value={c()?.title}
                onChange={(e) => props.setPrefs({ windows: { ...props.prefs.windows, [props.id]: e.currentTarget.value } })}
              >
                <For each={all()}>
                  {(w) => (
                    <option value={w.title} selected={w.title === c()?.title}>
                      {w.title}
                    </option>
                  )}
                </For>
              </select>
            </label>
          </Show>
        </div>
      </header>
      <Show when={c()} fallback={<p class="note">TokenGauge has no figures for this CLI's logins yet.</p>}>
        <dl class="pool-top">
          <Fig label="Remaining" value={pct(remaining(ls()))} note={`of ${pct(cap())}`} fraction={cap() ? remaining(ls()) / cap() : 0} />
          <Fig
            label="Usual week"
            value={week() ? pct(week()!.week) : '-'}
            note={
              week()
                ? `needed, of ${pct(cap())}${offerAt(offers(), t()) === 1 ? '' : ' outside the offer'}, from ${days(week()!.days)}${week()!.unseen.length ? `, without ${week()!.unseen.join(', ')}` : ''}`
                : 'under a day on record'
            }
          />
          <Fig
            label={ahead().poolEmpty ? 'Pool empty' : 'Pool outlook'}
            risk={!!ahead().poolEmpty}
            value={ahead().poolEmpty ? when(ahead().poolEmpty!) : pace() === null ? '-' : 'Enough'}
            note={ahead().poolEmpty ? (isUsual() ? 'in a usual week' : 'at this pace') : pace() === null ? noPace() : `through ${shortDay(horizon())}`}
          />
          <Fig
            label="First empty"
            risk={pace() !== null && !!ahead().firstEmpty}
            value={pace() === null ? '-' : ahead().firstEmpty ? ahead().firstEmpty!.name : 'None'}
            note={pace() === null ? noPace() : ahead().firstEmpty ? when(ahead().firstEmpty!.at) : 'before a reset'}
          />
          <Fig
            label={next()?.planned ? 'Next reset (planned)' : 'Next reset'}
            value={next() ? (pace() === null ? next()!.name : `+${pct(next()!.gain)}`) : 'None'}
            note={next() ? (pace() === null ? when(next()!.at) : `${next()!.name}, ${when(next()!.at)}`) : 'ahead'}
          />
          <Fig
            label="Burn"
            value={spent() === null ? '-' : rate(spent()!)}
            note={spent() === null ? 'not recorded yet' : `over the last ${hours()}h`}
          />
        </dl>
        <Show
          when={props.prefs.view === 'remaining'}
          fallback={
            <PoolChart
              from={from()}
              to={to()}
              now={t()}
              max={niceMax(Math.max(0.1, ...drain().map(([, v]) => v), ...drainAhead().map(([, v]) => v)))}
              was={drain()}
              ahead={drainAhead()}
              step={false}
              refills={[]}
              color={brand(props.id)}
              format={rate}
              label={`${props.name}'s pooled burn rate, recorded and projected`}
            />
          }
        >
          <PoolChart
            from={from()}
            to={to()}
            now={t()}
            max={cap()}
            was={was().points}
            ahead={pace() === null ? [] : ahead().points}
            alt={alt()}
            step
            refills={[...was().refills, ...(pace() === null ? [] : ahead().refills)]}
            color={brand(props.id)}
            format={pct}
            label={`${props.name}'s pooled remaining quota, recorded and projected`}
          />
        </Show>
        <ul class="legend pool-legend">
          <li>
            <i class="solid" />
            Recorded
          </li>
          <Show when={pace() !== null}>
            <li>
              <i class="dashed" />
              {isUsual() ? 'Projected, a usual week' : 'Projected'}
            </li>
          </Show>
          <Show when={props.prefs.view === 'remaining' && alt().length}>
            <li>
              <i class="dotted" />
              At the last {RECENT}h's pace
            </li>
          </Show>
          <Show when={c()!.leftOut.length}>
            <li class="u-sub">Left out, no known plan weight: {c()!.leftOut.join(', ')}</li>
          </Show>
        </ul>
        <div class="pool-logins">
          <table class="u-table">
            <thead>
              <tr>
                <th>Login</th>
                <th>Left</th>
                <th>{isUsual() ? 'Usual burn' : 'Burn'}</th>
                <Show when={c()!.weighted}>
                  <th
                    title={
                      isUsual()
                        ? "In units of the largest plan: each login's own usual hours, which need not add up to the pool's"
                        : 'In units of the largest plan, so the logins add up to the Burn figure'
                    }
                  >
                    Of the pool
                  </th>
                </Show>
                <th>{isUsual() ? 'Empty in a usual week' : 'Empty at its pace'}</th>
                <th>Resets</th>
              </tr>
            </thead>
            <tbody>
              <For each={each()}>
                {(l) => (
                  <tr>
                    <td>
                      {l.name}
                      <Show when={c()!.weighted}>
                        <small class="u-sub"> {factor(l.weight)}</small>
                      </Show>
                    </td>
                    <td>
                      <span class="pool-left">
                        <span aria-hidden="true"><i style={{ width: pct(l.left) }} /></span>
                        {pct(l.left)}
                      </span>
                    </td>
                    <td>{l.own === null ? '-' : rate(l.own)}</td>
                    <Show when={c()!.weighted}>
                      <td>{l.pooled === null ? '-' : rate(l.pooled)}</td>
                    </Show>
                    <td>{l.empty ? when(l.empty) : l.own === null ? '-' : l.own ? 'Resets first' : 'Not burning'}</td>
                    <td>{l.resetsAt ? when(l.resetsAt) : '-'}{l.planned && <strong> · Planned</strong>}</td>
                  </tr>
                )}
              </For>
            </tbody>
          </table>
        </div>
      </Show>
    </section>
  );
}

export function Quota(props: { id: string | null }) {
  const [prefs, setPrefsSignal] = createSignal<Prefs>({ ...DEFAULTS, ...(remembered('remuda-quota') || {}) });
  const setPrefs = (p: Partial<Prefs>) => {
    setPrefsSignal({ ...prefs(), ...p });
    remember('remuda-quota', prefs());
  };
  const [offset, setOffset] = createSignal(0);
  const providers = () => inUse(store.s!).filter((p) => windows(p.id).length);
  const shown = () => (props.id ? providers().filter((p) => p.id === props.id) : providers());
  const from = () => dayFrom(now(), offset() * 7 - LEAD);
  return (
    <div class="page quota">
      <header class="page-head">
        <div>
          <h1>Quota</h1>
          <p class="page-sub">Remaining quota and projected resets for each CLI.</p>
        </div>
        <div class="pool-range">
          <span>
            {shortDay(from())} to {shortDay(dayFrom(from(), SPAN - 1))}
          </span>
          <button class="btn icon-btn" aria-label="Earlier" disabled={offset() <= -2} onClick={() => setOffset(offset() - 1)}>
            ‹
          </button>
          <button class="btn" disabled={offset() === 0} onClick={() => setOffset(0)}>
            Today
          </button>
          <button class="btn icon-btn" aria-label="Later" disabled={offset() >= 4} onClick={() => setOffset(offset() + 1)}>
            ›
          </button>
        </div>
      </header>
      <div class="u-filters">
        <Show when={providers().length > 1}>
          <div class="chips" role="group" aria-label="CLI">
            <button type="button" class="chip" aria-pressed={!props.id} onClick={() => go({ page: 'quota', id: null })}>
              All
            </button>
            <For each={providers()}>
              {(p) => (
                <button type="button" class="chip" aria-pressed={props.id === p.id} onClick={() => go({ page: 'quota', id: p.id })}>
                  <ProviderIcon provider={p.id} size={16} />
                  {p.name}
                </button>
              )}
            </For>
          </div>
        </Show>
      </div>
      <div class="u-filters">
        <Chips
          label="View"
          value={prefs().view}
          options={[
            ['remaining', 'Remaining'],
            ['drain', 'Drain rate'],
          ]}
          onPick={(view) => setPrefs({ view })}
        />
        <div class="pool-pace">
          <span class="u-label">Pace</span>
          <Chips<Pace>
            label="Pace"
            value={prefs().pace}
            options={[
              ['usual', 'Usual week'],
              [1, 'Last 1h'],
              [3, 'Last 3h'],
              [6, 'Last 6h'],
            ]}
            onPick={(pace) => setPrefs({ pace })}
          />
        </div>
        <label class="u-select">
          <span class="u-label">Future usage</span>
          <select value={prefs().future} onChange={(e) => setPrefs({ future: Number(e.currentTarget.value) })}>
            <For each={FUTURES}>{([v, text]) => <option value={v}>{text}</option>}</For>
          </select>
        </label>
      </div>
      <details class="pool-method">
        <summary>How the forecast works</summary>
        <p>Each CLI pools its logins. The forecast spends the login that resets soonest first, then refills it at its reset. Usual week follows your hourly pattern. Recent pace assumes the selected burn rate continues. Future usage scales the projection, leaving each login’s own pace unchanged.</p>
      </details>
      <PlannedResets id={props.id} />
      <Show when={shown().length} fallback={<p class="note">TokenGauge has no usage figures for any CLI yet.</p>}>
        <For each={shown()}>{(p) => <Pool id={p.id} name={p.name} prefs={prefs()} offset={offset()} setPrefs={setPrefs} />}</For>
      </Show>
    </div>
  );
}
