import { createMemo, For, Show } from 'solid-js';
import { createStore } from 'solid-js/store';
import { brand } from '../brand';
import { date, plural, until, usedTone } from '../format';
import { now, store } from '../state';
import { remember, remembered } from '../storage';
import type { Provider } from '../types';
import { inUse, liveOf, loginsOf, providerUsage, resetsAt } from '../windows';
import { ChartRows } from './Charts';
import { Meter } from './Meter';
import { ProviderIcon } from './ProviderIcon';
import { href } from '../route';

const [picks, setPicks] = createStore<Record<string, string>>(remembered('remuda-tiles') || {});
const [modes, setModes] = createStore<Record<string, 'weighted' | 'absolute'>>(remembered('remuda-weighting') || {});

const ESTIMATE =
  "Weighted by each plan's nominal multiplier, in units of the largest plan, as TokenGauge does. The real limits are not published, so this is an estimate.";

export function Strip() {
  const providers = createMemo(() => inUse(store.s!));
  const hasUsage = (p: Provider) => windows(p.id).length > 0;
  return (
    <section class="cli-usage">
      <header>
        <h2>CLI usage</h2>
        <a class="link" href={href({ page: 'quota', id: null })}>View all quota ↗</a>
      </header>
      <div class="strip">
        <For each={providers().filter(hasUsage)}>{(p) => <Tile p={p} link />}</For>
      </div>
      <For each={providers().filter((p) => !hasUsage(p))}>{(p) => <Tile p={p} link />}</For>
    </section>
  );
}

const canWeigh = (id: string) => store.s!.shown?.[id]?.weighable ?? false;
export const weighted = (id: string) => canWeigh(id) && modes[id] !== 'absolute';

export const windows = (id: string) => store.s!.shown?.[id]?.[weighted(id) ? 'weighted' : 'absolute'] ?? [];

export function Weighting(props: { id: string }) {
  const setMode = (mode: 'weighted' | 'absolute') => {
    setModes(props.id, mode);
    remember('remuda-weighting', { ...modes });
  };
  return (
    <Show when={canWeigh(props.id)}>
      <div class="weighting" role="group" aria-label="How logins add up">
        <button aria-pressed={weighted(props.id)} title="Each login counts by its plan's multiplier" onClick={() => setMode('weighted')}>
          Weighted
        </button>
        <button aria-pressed={!weighted(props.id)} title="Each login counts once" onClick={() => setMode('absolute')}>
          Absolute
        </button>
      </div>
    </Show>
  );
}

function lead(id: string) {
  const all = windows(id);
  if (!all.length) return null;
  return all.find((w) => w.title === picks[id]) || all.reduce((a, b) => (b.pooled > a.pooled ? b : a));
}

export function Tile(props: { p: Provider; link?: boolean; bare?: boolean }) {
  const s = () => store.s!;
  const creds = () => loginsOf(s(), props.p.id);
  const active = () => creds().find((c) => c.active);
  const live = () => liveOf(s(), props.p.id);
  const usage = () => providerUsage(s(), props.p.id);
  const combined = createMemo(() => windows(props.p.id));
  const shown = () => lead(props.p.id)!;
  const others = () => combined().filter((w) => w !== shown());
  const pick = (title: string) => {
    setPicks(props.p.id, title);
    remember('remuda-tiles', { ...picks });
  };
  return (
    <div class="tile" classList={{ bare: props.bare, idle: !props.bare && !combined().length }} style={{ '--brand': brand(props.p.id) }}>
      <Show when={!props.bare}>
        <div class="tile-head">
          <ProviderIcon provider={props.p.id} size={30} />
          <div>
            <Show when={props.link} fallback={<b>{props.p.name}</b>}>
              <a class="tile-link" href={href({ page: 'cli', id: props.p.id, tab: 'logins' })}>
                {props.p.name}
              </a>
            </Show>
            <span>{plural(creds().length, 'login')}</span>
          </div>
        </div>
      </Show>
      <Show
        when={combined().length}
        fallback={
          <div class="big">
            <small>{usage()?.behind ? 'waiting for TokenGauge' : 'no usage figures'}</small>
          </div>
        }
      >
        <div class="tile-window">
          <span>{shown().title}</span>
          <Weighting id={props.p.id} />
        </div>
        <div class="big" title={shown().weighted ? ESTIMATE : undefined}>
          {shown().used}%<small>of {shown().of}%</small>
        </div>
        <div
          class="segments"
          role="img"
          aria-label={shown()
            .parts.map((p) => `${p.name} ${p.window.usedPercent}%`)
            .join(', ')}
        >
          <ChartRows each={shown().parts} by={(row) => row.name}>
            {(p, i) => (
              <div
                class="segment"
                classList={{ active: p().active }}
                style={{ 'flex-grow': shown().widths[i()] }}
                title={`${p().name}${p().active ? ' (in use)' : ''}: ${p().window.usedPercent}%${shown().weighted ? ` × ${p().weight}` : ''}`}
              >
                <Meter fraction={p().window.usedPercent / 100} tone={usedTone(p().window.usedPercent)} />
              </div>
            )}
          </ChartRows>
        </div>
        <Show when={shown().leftOut.length}>
          <div class="under">Not in the total, no known plan weight: {shown().leftOut.join(', ')}</div>
        </Show>
        <Show when={resetsAt(shown())}>
          {(at) => (
            <div class="under">
              Next reset <b>{until(at(), now())}</b>, {date(at())}
            </div>
          )}
        </Show>
      </Show>
      <div class="under">
        <Show
          when={active()}
          fallback={
            live()?.state === 'unstored'
              ? 'A login remuda has not stored is in use'
              : live()?.state === 'signed_out'
                ? 'Signed out'
                : 'No stored login in use'
          }
        >
          <span class="spec">{active()!.name}</span> in use
        </Show>
      </div>
      <Show when={others().length}>
        <div class="others">
          <ChartRows each={others()} by={(row) => row.title}>
            {(w) => (
              <div class="other">
                <span>{w().title}</span>
                <b>{w().used}%</b>
                <span>of {w().of}%</span>
                <button class="linkish" aria-label={`Show ${w().title}`} onClick={() => pick(w().title)}>
                  Show
                </button>
              </div>
            )}
          </ChartRows>
        </div>
      </Show>
    </div>
  );
}
