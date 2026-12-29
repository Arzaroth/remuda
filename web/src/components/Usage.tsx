import { batch, createEffect, createMemo, createSignal, For, on, onMount, Show } from 'solid-js';
import { api } from '../api';
import { plural } from '../format';
import {
  MEASURES,
  OTHER,
  SPLITS,
  measured,
  places,
  ranking,
  sift,
  splitFor,
  stacks,
  toggled,
  type Measure,
  type SplitBy,
} from '../insight';
import { createInspection } from '../inspection';
import { now, store } from '../state';
import { href } from '../route';
import { RANGES, days, measure, setDays, setMeasure, setSplit, splitBy } from '../usageView';
import {
  axisMoney,
  cacheHit,
  compact,
  daily,
  lastDays,
  loginName,
  money,
  percent,
  sum,
  total,
  usdOf,
  type Split,
  type SpendAnswer,
  type SpendRow,
  type Sum,
} from '../spend';
import {
  averageLatency,
  dayOf,
  successRate,
  tally,
  tallyBy,
  tps,
  type Outcome,
  type RequestRow,
  type RequestsAnswer,
} from '../requests';
import { Chips } from './Chips';
import { Legend, LineChart, SplitBar, StackedBars, Toggles, type Series } from './Charts';
import { ProviderIcon } from './ProviderIcon';
import { Value } from './Value';
import type { ValueAnswer } from '../value';

const SLOTS = ['var(--c1)', 'var(--c2)', 'var(--c3)', 'var(--c4)', 'var(--c5)', 'var(--c6)', 'var(--c7)'];
const OTHER_COLOUR = 'var(--c-rest)';

const TYPES = [
  ['input', 'New input', 'var(--c1)'],
  ['cacheWrite', 'Cache write', 'var(--c2)'],
  ['cacheRead', 'Cache read', 'var(--c3)'],
  ['output', 'Output', 'var(--c4)'],
] as const;

const zeros = (n: number) => new Array<number>(n).fill(0);

const nameOf = (id: string) => store.s?.providers.find((p) => p.id === id)?.name ?? id;

/** A colour per model, fixed by its spend over the whole range so a filter never repaints one. */
function palette(models: string[]): (model: string) => string {
  const slots = new Map(models.slice(0, SLOTS.length).map((m, i) => [m, SLOTS[i]]));
  return (model) => slots.get(model) ?? OTHER_COLOUR;
}

function typeParts(s: Split, shown: (v: number) => string, shares = false) {
  const all = total(s);
  const text = (v: number) => (shares && all > 0 ? `${shown(v)} (${percent(v / all)})` : shown(v));
  return TYPES.map(([k, label, color]) => ({ label, color, value: s[k], shown: text(s[k]) }));
}

function Stat(props: { label: string; value: string; note?: string }) {
  return (
    <div class="u-stat">
      <span>{props.label}</span>
      <b>{props.value}</b>
      <Show when={props.note}>
        <small>{props.note}</small>
      </Show>
    </div>
  );
}

function costOf(s: Sum) {
  return s.unpriced && s.usd === 0 ? 'unpriced' : money(s.usd) + (s.unpriced ? '+' : '');
}

function ModelDetail(props: { model: string; rows: SpendRow[]; days: string[]; color: string; all: number; onClose: () => void }) {
  const mine = createMemo(() => props.rows.filter((r) => r.model === props.model));
  const s = createMemo(() => sum(mine()));
  const tokens = () => total(s().tokens);
  const series = createMemo((): Series[] => [
    { id: props.model, label: props.model, color: props.color, values: daily(mine(), props.days, () => '', usdOf).get('') ?? props.days.map(() => 0) },
  ]);
  const hit = () => cacheHit(s().tokens);
  let card!: HTMLElement;
  onMount(() => {
    const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
    card.scrollIntoView({ behavior: still ? 'auto' : 'smooth', block: 'nearest' });
  });
  return (
    <section class="u-card u-detail" aria-label={props.model} ref={card}>
      <header class="u-detail-head">
        <div>
          <h2 class="spec">{props.model}</h2>
          <p class="page-sub">
            {nameOf(mine()[0]?.provider ?? '')} · {props.all > 0 ? percent(s().usd / props.all) : '0%'} of the cost
          </p>
        </div>
        <button class="btn" onClick={() => props.onClose()}>
          Close
        </button>
      </header>
      <div class="u-stats">
        <Stat label="Cost" value={costOf(s())} />
        <Stat label="Tokens" value={compact(tokens())} />
        <Stat label="Per 1M tokens" value={tokens() > 0 && !s().unpriced ? money((s().usd / tokens()) * 1e6) : '-'} />
        <Stat label="Cache hit" value={hit() === null ? '-' : percent(hit()!)} />
      </div>
      <LineChart dates={props.days} series={series()} format={money} label={`Daily cost of ${props.model}`} />
      <div class="u-two">
        <div>
          <h3>Cost by type</h3>
          <SplitBar label="Cost by type" parts={typeParts(s().costs, money)} />
        </div>
        <div>
          <h3>Tokens by type</h3>
          <SplitBar label="Tokens by type" parts={typeParts(s().tokens, compact)} />
        </div>
      </div>
    </section>
  );
}

const NOUN: Record<SplitBy, string> = { model: 'model', cli: 'CLI', login: 'login' };
const COLOURS = 6;

function Figures(props: { sum: Sum; measure: Measure; sessions: boolean; clis: number }) {
  const hit = () => cacheHit(props.sum.tokens);
  const all = () => total(props.sum.tokens);
  const shown = (m: Measure) => (m === 'spend' ? costOf(props.sum) : compact(measured[m](props.sum)));
  const note = (m: Measure) => {
    if (m === 'spend') return 'priced by TokenGauge at API rates';
    if (m === 'tokens') return hit() === null ? 'no input tokens' : `${percent(hit()!)} of the input from cache`;
    if (m === 'output') return all() > 0 ? `${percent(props.sum.tokens.output / all())} of all tokens` : 'no tokens';
    return props.sessions ? `in ${plural(props.clis, 'CLI')}` : 'not on record';
  };
  return (
    <fieldset class="u-figures">
      <legend class="sr">What the chart shows</legend>
      <For each={MEASURES}>
        {([m, label]) => (
          <label class="u-figure">
            <input
              class="sr"
              type="radio"
              name="usage-measure"
              checked={props.measure === m}
              disabled={m === 'sessions' && !props.sessions}
              onChange={() => setMeasure(m)}
            />
            <span>{label}</span>
            <b>{m === 'sessions' && !props.sessions ? '-' : shown(m)}</b>
            <small>{note(m)}</small>
          </label>
        )}
      </For>
    </fieldset>
  );
}

function Spend(props: { answer: SpendAnswer; days: number; provider: string | null; login: string | null }) {
  const [model, setModel] = createSignal<string | null>(null);
  const [hidden, setHidden] = createSignal<ReadonlySet<string>>(new Set());
  const range = createMemo(() => lastDays(props.days, now()));
  const all = createMemo(() => {
    const wanted = new Set(range());
    return (props.answer.export?.rows ?? []).filter((r) => wanted.has(r.date));
  });
  const rows = createMemo(() =>
    all().filter(
      (r) => (!props.provider || r.provider === props.provider) && (props.login === null || (r.login ?? '') === props.login),
    ),
  );
  const s = createMemo(() => sum(rows()));
  const sessions = () => s().sessions > 0;
  const shows = (): Measure => (measure() === 'sessions' && !sessions() ? 'spend' : measure());
  const split = createMemo(() => splitFor(shows(), splitBy()));
  createEffect(on(split, () => setHidden(new Set<string>()), { defer: true }));

  const order = createMemo(() => places(all(), split()));
  const colour = (id: string) => ((order().get(id) ?? COLOURS) < COLOURS ? SLOTS[order().get(id)!] : OTHER_COLOUR);
  const name = (id: string) =>
    split() === 'cli' ? nameOf(id) : split() === 'login' ? loginName(id || null, props.answer.logins) : id;
  const series = createMemo((): Series[] =>
    stacks(rows(), range(), split(), shows(), order(), COLOURS).map((x) => ({
      id: x.id,
      label: x.id === OTHER ? plural(x.folds, `other ${NOUN[split()]}`) : name(x.id),
      color: colour(x.id),
      values: x.values,
    })),
  );
  const left = createMemo(() => sift(series(), hidden()));
  const written = (v: number) => (shows() === 'spend' ? money(v) : compact(v));
  const label = () => MEASURES.find(([m]) => m === shows())![1];
  const keyOf = (id: string) => (order().get(id) ?? 0) >= COLOURS ? OTHER : id;
  const off = (id: string) => hidden().has(keyOf(id));
  const highlight = createInspection();
  createEffect(() => highlight.retain(series().map((s) => s.id)));
  const lit = createMemo(() => left().shown.find((s) => s.id === highlight.current())?.id);
  const ranked = createMemo(() => ranking(rows(), split(), shows()));
  const entries = createMemo(() => new Map(ranked().map((e) => [e.id, e])));
  const proxied = createMemo(() => sum(rows().filter((r) => r.source === 'proxy')));
  const uncached = () => s().tokens.input + s().tokens.cacheWrite;
  const hour = createMemo(() => rows().reduce((a, r) => a + (r.tokens.cw1h ?? 0), 0));
  let toggles!: HTMLDivElement;
  const showAll = () => {
    setHidden(new Set<string>());
    toggles.querySelector('button')?.focus();
  };
  const facts = (x: Sum) =>
    [
      shows() !== 'spend' && costOf(x),
      shows() !== 'tokens' && `${compact(total(x.tokens))} tokens`,
      shows() !== 'output' && `${compact(x.tokens.output)} output`,
      split() === 'cli' && shows() !== 'sessions' && x.sessions > 0 && plural(x.sessions, 'session'),
      cacheHit(x.tokens) !== null && `${percent(cacheHit(x.tokens)!)} cache hit`,
    ]
      .filter(Boolean)
      .join(' · ');
  return (
    <>
      <Figures sum={s()} measure={shows()} sessions={sessions()} clis={new Set(rows().map((r) => r.provider)).size} />
      <section class="u-card">
        <header class="u-chart-head">
          <h3>
            {label()} per day, by {NOUN[split()]}
          </h3>
          <Show when={shows() !== 'sessions'} fallback={<small>Sessions are counted per CLI only.</small>}>
            <Chips label="Split by" value={split()} options={SPLITS} onPick={setSplit} />
          </Show>
        </header>
        <Show when={rows().length > 0} fallback={<p class="page-sub">Nothing on record here for this range.</p>}>
          <Show
            when={left().shown.length > 0}
            fallback={<p class="u-blank">Every {NOUN[split()]} is hidden, so there is nothing to draw.</p>}
          >
            <StackedBars
              dates={range()}
              series={left().shown}
              highlight={lit()}
              format={written}
              label={`${label()} per day by ${NOUN[split()]}`}
              axis={shows() === 'spend' ? axisMoney : undefined}
              whole={shows() !== 'spend'}
            />
          </Show>
          <Toggles ref={toggles} label={`${NOUN[split()]}s on the chart`} series={series()} hidden={hidden()} highlight={highlight} onToggle={(id) => setHidden(toggled(hidden(), id))} />
          <div class="u-hidden" role="status">
            <Show when={left().off > 0}>
              <span>
                {left().off} of {series().length} hidden: {written(left().offValue)} of {written(measured[shows()](s()))} is off the chart.
              </span>
              <button type="button" class="btn" onClick={showAll}>
                Show all
              </button>
            </Show>
          </div>
        </Show>
      </section>
      <Show when={rows().length > 0}>
        <div class="u-two u-top">
          <section class="u-card">
            <h3>
              {label()} by {NOUN[split()]}
            </h3>
            <ol class="u-list u-rank">
              <For each={ranked().map((e) => e.id)}>
                {(id) => {
                  const e = () => entries().get(id)!;
                  const icon = () => (split() === 'cli' ? id : split() === 'login' ? props.answer.logins?.[id]?.provider : undefined);
                  return (
                    <Show when={entries().has(id)}>
                      <li classList={{ highlighted: lit() === keyOf(id) }}>
                        <i class="u-key" style={{ background: colour(id) }} />
                        <span class="u-name">
                          <Show when={icon()}>{(p) => <ProviderIcon provider={p()} size={16} />}</Show>
                          <Show when={split() === 'model'} fallback={name(id)}>
                            <button class="u-link" title="Open this model" onClick={() => setModel(id)}>
                              {id}
                            </button>
                          </Show>
                          <Show when={off(id)}>
                            <small>hidden</small>
                          </Show>
                        </span>
                        <b>
                          {shows() === 'spend' ? costOf(e().sum) : written(e().value)}
                          <small>{e().share === null ? '-' : percent(e().share!)}</small>
                        </b>
                        <span class="u-share">
                          <i style={{ width: `${(e().share ?? 0) * 100}%`, background: colour(id) }} />
                        </span>
                        <small class="u-sub">{facts(e().sum)}</small>
                      </li>
                    </Show>
                  );
                }}
              </For>
            </ol>
            <Show when={split() === 'login' && entries().has('')}>
              <p class="page-sub">Spend from before remuda recorded who spent it is unattributed.</p>
            </Show>
            <Show when={proxied().usd > 0 || total(proxied().tokens) > 0}>
              <p class="page-sub">
                {costOf(proxied())} of the cost went through the API proxy, by clients that keep no transcript.
              </p>
            </Show>
          </section>
          <section class="u-card">
            <h3>Tokens by kind</h3>
            <SplitBar label="Tokens by kind" parts={typeParts(s().tokens, compact, true)} />
            <p class="page-sub">
              {compact(uncached())} of the {compact(uncached() + s().tokens.cacheRead)} input tokens did not come from the cache.
              <Show when={hour() > 0}>
                {' '}
                Of the cache writes, {compact(hour())} were kept for an hour and {compact(s().tokens.cacheWrite - hour())} for five minutes.
              </Show>
            </p>
            <h3>Cost by kind</h3>
            <SplitBar label="Cost by kind" parts={typeParts(s().costs, money, true)} />
            <Show when={s().unpriced}>
              <p class="page-sub">Some use has no price yet, so the cost leaves it out.</p>
            </Show>
          </section>
        </div>
      </Show>
      <Show when={model()}>
        {(m) => (
          <ModelDetail
            model={m()}
            rows={rows()}
            days={range()}
            color={split() === 'model' ? colour(m()) : SLOTS[0]}
            all={s().usd}
            onClose={() => setModel(null)}
          />
        )}
      </Show>
    </>
  );
}

function Requests(props: { answer: RequestsAnswer; days: number; provider: string | null; login: string | null; key: string | null }) {
  const key = () => props.key;
  const range = createMemo(() => lastDays(props.days, now()));
  const rows = createMemo(() =>
    props.answer.rows.filter(
      (r) =>
        (!props.provider || r.provider === props.provider) &&
        (props.login === null || (r.login ?? '') === props.login) &&
        (key() === null || (r.key ?? '') === key()),
    ),
  );
  const t = createMemo(() => tally(rows()));
  const color = createMemo(() => palette(tallyBy(props.answer.rows, (r) => r.model).map(([m]) => m)));
  const models = createMemo(() => tallyBy(rows(), (r) => r.model));
  const logins = createMemo(() => tallyBy(rows(), (r) => r.login ?? ''));
  const perDay = (value: (r: RequestRow) => number, keyOf: (r: RequestRow) => string) => {
    const index = new Map(range().map((d, i) => [d, i]));
    const out = new Map<string, number[]>();
    for (const r of rows()) {
      const i = index.get(dayOf(r.at));
      if (i === undefined) continue;
      const k = keyOf(r);
      if (!out.has(k)) out.set(k, new Array(range().length).fill(0));
      out.get(k)![i] += value(r);
    }
    return out;
  };
  const trend = createMemo((): Series[] => {
    const per = perDay((r) => total({ input: r.tokens.i ?? 0, output: r.tokens.o ?? 0, cacheWrite: (r.tokens.cw5 ?? 0) + (r.tokens.cw1h ?? 0), cacheRead: r.tokens.cr ?? 0 }), (r) => r.model);
    return models().map(([m]) => ({ id: m, label: m, color: color()(m), values: per.get(m) ?? zeros(range().length) }));
  });
  const [selected, setSelected] = createSignal<Outcome | null>(null);
  const activity = createMemo((): (Series & { id: Outcome })[] => {
    const per = perDay((r) => r.requests, (r) => r.outcome);
    return [
      { id: 'ok', label: 'Success', color: 'var(--good)', values: per.get('ok') ?? zeros(range().length) },
      { id: 'failed', label: 'Failed', color: 'var(--bad)', values: per.get('failed') ?? zeros(range().length) },
      { id: 'canceled', label: 'Canceled', color: 'var(--c-rest)', values: per.get('canceled') ?? zeros(range().length) },
    ];
  });
  const dailyOutcomes = createMemo(() => activity().filter((s) => !selected() || s.id === selected()));
  const outcomeLabel = () => {
    const id = selected();
    return id ? `${id === 'ok' ? 'Successful' : dailyOutcomes()[0].label} requests per day` : 'Requests per day';
  };
  const minutes = () => props.days * 24 * 60;
  const rate = () => successRate(t());
  const hit = () => cacheHit(t().tokens);
  const speed = () => tps(t());
  const latency = () => averageLatency(t());
  const failing = createMemo(() => models().filter(([, x]) => x.failed > 0).sort((a, b) => b[1].failed - a[1].failed).slice(0, 3));
  return (
    <Show
      when={props.answer.rows.length > 0}
      fallback={
        <p class="note">
          No request through the API proxy in this range. The proxy logs every request it answers;{' '}
          <a href={href({ page: 'proxy' })}>turn it on</a> and point a client at it.
        </p>
      }
    >
      <section class="u-card u-performance">
        <div class="u-stats">
          <Stat label="Output tokens/s" value={speed() === null ? '-' : speed()!.toFixed(1)} />
          <Stat label="Tokens" value={compact(total(t().tokens))} />
          <Stat label="Success rate" value={rate() === null ? '-' : percent(rate()!)} note="Excludes cancellations" />
          <Stat label="Cache hit" value={hit() === null ? '-' : percent(hit()!)} />
          <Stat label="Average latency" value={latency() === null ? '-' : `${(latency()! / 1000).toFixed(2)} s`} />
          <Stat label="Requests/min" value={(t().requests / minutes()).toFixed(2)} />
        </div>
      </section>
      <section class="u-card u-activity">
        <div class="u-outcomes">
          <h3>Request outcomes</h3>
          <div class="u-ring">
            <svg viewBox="0 0 100 100" aria-hidden="true">
              <circle cx="50" cy="50" r="44" stroke="var(--track)" />
              <For each={activity().map((s) => s.id)}>
                {(id, i) => {
                  const share = (n: number) => t().requests ? 100 * n / t().requests : 0;
                  const offset = () => activity().slice(0, i()).reduce((v, s) => v + share(t()[s.id]), 0);
                  return (
                    <circle
                      cx="50" cy="50" r="44" pathLength="100" stroke={activity()[i()].color}
                      stroke-dasharray={`${share(t()[id])} 100`} stroke-dashoffset={-offset()}
                      classList={{ faded: !!selected() && id !== selected() }}
                    />
                  );
                }}
              </For>
            </svg>
            <strong>{compact(t().requests)}</strong>
            <span>Requests</span>
          </div>
          <div role="group" aria-label="Isolate an outcome on the daily chart">
            <For each={activity().map((s) => s.id)}>
              {(id, i) => (
                <button
                  type="button" aria-pressed={selected() === id}
                  onClick={() => setSelected(selected() === id ? null : id)}
                >
                  <i class="u-key" style={{ background: activity()[i()].color }} />
                  {activity()[i()].label}
                  <b>{compact(t()[id])}</b>
                </button>
              )}
            </For>
          </div>
        </div>
        <div class="u-activity-chart">
          <header class="u-chart-head">
            <h3>{outcomeLabel()}</h3>
            <Show when={selected()}>
              <button type="button" class="u-link" onClick={() => setSelected(null)}>Show all outcomes</button>
            </Show>
          </header>
          <StackedBars dates={range()} series={dailyOutcomes()} format={compact} label={outcomeLabel()} whole />
        </div>
      </section>
      <div class="u-two">
        <section class="u-card">
          <h3>Token trend</h3>
          <StackedBars dates={range()} series={trend()} format={compact} label="Tokens per day per model" whole />
          <Legend series={trend()} />
        </section>
        <section class="u-card">
          <h3>Token breakdown</h3>
          <SplitBar label="Tokens by type" parts={typeParts(t().tokens, compact)} />
          <p class="page-sub">
            {t().reasoning > 0 ? `${compact(t().reasoning)} of the output was reasoning.` : ''}
          </p>
          <Show when={failing().length > 0}>
            <table class="u-table u-gap">
              <thead>
                <tr>
                  <th>Most failures</th>
                  <th>Failed / requests</th>
                </tr>
              </thead>
              <tbody>
                <For each={failing()}>
                  {([m, x]) => (
                    <tr>
                      <td>{m}</td>
                      <td>
                        {x.failed} / {x.requests}
                      </td>
                    </tr>
                  )}
                </For>
              </tbody>
            </table>
          </Show>
        </section>
      </div>
      <div class="u-two">
        <section class="u-card">
          <h3>Model consumption</h3>
          <ul class="u-list">
            <For each={models()}>
              {([m, x]) => (
                <li>
                  <i class="u-key" style={{ background: color()(m) }} />
                  <span class="u-name">
                    {m} <small>{x.requests} requests</small>
                  </span>
                  <b>{compact(total(x.tokens))}</b>
                  <small class="u-sub">{total(t().tokens) > 0 ? percent(total(x.tokens) / total(t().tokens)) : '-'} of tokens</small>
                </li>
              )}
            </For>
          </ul>
        </section>
        <section class="u-card">
          <h3>Logins</h3>
          <ul class="u-list">
            <For each={logins()}>
              {([name, x]) => (
                <li>
                  <span class="u-dot" />
                  <span class="u-name">{name || 'Not a stored login'}</span>
                  <b>{compact(total(x.tokens))}</b>
                  <small class="u-sub">{x.requests} requests</small>
                </li>
              )}
            </For>
          </ul>
        </section>
      </div>
    </Show>
  );
}

export function Usage(props: { tab: 'spend' | 'requests' | 'value' }) {
  const [provider, setProvider] = createSignal<string | null>(null);
  const [login, setLogin] = createSignal<string | null>(null);
  const [key, setKey] = createSignal<string | null>(null);
  const [spend, setSpend] = createSignal<SpendAnswer | null>(null);
  const [requests, setRequests] = createSignal<RequestsAnswer | null>(null);
  const [answered, setAnswered] = createSignal({ spend: days(), requests: days() });
  const [value, setValue] = createSignal<ValueAnswer | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  let fetches = 0;
  createEffect(on(() => props.tab, () => setLogin(null), { defer: true }));
  createEffect(
    on([now, days, () => props.tab], ([, d, tab]) => {
      const seq = ++fetches;
      const land = (put: () => void) => seq === fetches && batch(() => (put(), setError(null)));
      const done = (e: unknown) => seq === fetches && setError((e as Error).message);
      if (tab === 'spend')
        api<SpendAnswer>('/api/usage/spend', { days: d }).then((r) => land(() => (setSpend(r), setAnswered((a) => ({ ...a, spend: d })))), done);
      else if (tab === 'value') api<ValueAnswer>('/api/usage/value', {}).then((r) => land(() => setValue(r)), done);
      else
        api<RequestsAnswer>('/api/usage/requests', { days: d }).then((r) => land(() => (setRequests(r), setAnswered((a) => ({ ...a, requests: d })))), done);
    }),
  );
  const waiting = () =>
    !error() &&
    ((props.tab === 'spend' && !!spend() && answered().spend !== days()) ||
      (props.tab === 'requests' && !!requests() && answered().requests !== days()));
  const providerIds = createMemo(() => {
    const ids = new Set<string>();
    for (const r of spend()?.export?.rows ?? []) ids.add(r.provider);
    for (const r of requests()?.rows ?? []) ids.add(r.provider);
    for (const w of value()?.weeks ?? []) ids.add(w.provider);
    return [...ids];
  });
  const keys = createMemo(() => [...new Set((requests()?.rows ?? []).map((r) => r.key ?? ''))].sort());
  const loginOptions = createMemo((): [string | null, string][] => {
    const seen = new Map<string, string>();
    if (props.tab === 'spend') {
      for (const r of spend()?.export?.rows ?? []) seen.set(r.login ?? '', loginName(r.login, spend()?.logins));
    } else if (props.tab === 'value') {
      for (const w of value()?.weeks ?? []) if (w.login) seen.set(w.login, w.login);
    } else {
      for (const r of requests()?.rows ?? []) seen.set(r.login ?? '', r.login ?? 'Not a stored login');
    }
    return [[null, 'Every login'], ...[...seen].sort((a, b) => a[1].localeCompare(b[1]))];
  });
  return (
    <div class="page usage">
      <header class="page-head">
        <div>
          <h1>Usage</h1>
          <p class="page-sub">
            {props.tab === 'value' ? 'Compare how much each weekly allowance buys at API prices.'
              : props.tab === 'requests' ? 'Traffic, response times and tokens recorded by the API proxy.'
              : 'Spend at API prices, estimated by TokenGauge.'}
          </p>
        </div>
      </header>
      <nav class="page-tabs" aria-label="Usage">
        <a aria-current={props.tab === 'spend' ? 'page' : undefined} href={href({ page: 'usage', tab: 'spend' })}>
          Spend
        </a>
        <a aria-current={props.tab === 'requests' ? 'page' : undefined} href={href({ page: 'usage', tab: 'requests' })}>
          Proxy requests
        </a>
        <a aria-current={props.tab === 'value' ? 'page' : undefined} href={href({ page: 'usage', tab: 'value' })}>
          Value
        </a>
      </nav>
      <div class="u-filters">
        <Show when={props.tab !== 'value'}>
          <Chips label="Range" value={days()} options={RANGES} onPick={setDays} />
          <Show when={waiting()}>
            <span class="note" role="status">
              Asking for {RANGES.find(([n]) => n === days())?.[1]}…
            </span>
          </Show>
        </Show>
        <Show when={providerIds().length > 1}>
          <Chips
            label="CLI"
            value={provider()}
            options={[[null, 'Every CLI'] as const, ...providerIds().map((id) => [id, nameOf(id)] as const)]}
            onPick={setProvider}
          />
        </Show>
        <Show when={props.tab === 'requests' && keys().length > 1}>
          <Chips
            label="Key"
            value={key()}
            options={[[null, 'Every key'] as const, ...keys().map((k) => [k, k || 'No key'] as const)]}
            onPick={setKey}
          />
        </Show>
        <Show when={loginOptions().length > 2}>
          <label class="u-select">
            <span class="sr">Login</span>
            <select value={login() ?? '*'} onChange={(e) => setLogin(e.currentTarget.value === '*' ? null : e.currentTarget.value)}>
              <For each={loginOptions()}>{([v, text]) => <option value={v ?? '*'}>{text}</option>}</For>
            </select>
          </label>
        </Show>
      </div>
      <Show when={error()}>
        <p class="note">{error()}</p>
      </Show>
      <Show when={props.tab === 'spend'}>
        <Show when={spend()} fallback={<p class="note">Asking TokenGauge…</p>}>
          {(a) => (
            <Show when={a().export} fallback={<p class="note">No spend to show: {a().unavailable}.</p>}>
              <Spend answer={a()} days={answered().spend} provider={provider()} login={login()} />
            </Show>
          )}
        </Show>
      </Show>
      <Show when={props.tab === 'requests'}>
        <Show when={requests()}>{(a) => <Requests answer={a()} days={answered().requests} provider={provider()} login={login()} key={key()} />}</Show>
      </Show>
      <Show when={props.tab === 'value'}>
        <Show when={value()} fallback={<p class="note">Asking TokenGauge…</p>}>
          {(a) => (
            <Show when={a().weeks} fallback={<p class="note">No value to show: {a().unavailable}.</p>}>
              <Value answer={a()} provider={provider()} login={login()} />
            </Show>
          )}
        </Show>
      </Show>
    </div>
  );
}
