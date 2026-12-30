import { batch, createEffect, createMemo, createSignal, on, onCleanup, onMount, Show, type JSX } from 'solid-js';
import { api } from '../api';
import { GLANCES, REACH, asked, changeText, emptyNote, periods, requestFigure, spendFigures, type Figure } from '../compare';
import type { Measure } from '../insight';
import type { RequestsAnswer } from '../requests';
import { href, type Route } from '../route';
import { compact, money, percent, type SpendAnswer } from '../spend';
import { now, store } from '../state';
import { remember, remembered } from '../storage';
import { setDays, setMeasure } from '../usageView';
import { Chips } from './Chips';
import { Spark, short } from './Charts';

const kept = remembered<number>('remuda-overview-days');
const [range, setRange] = createSignal<number>(GLANCES.find(([n]) => n === kept)?.[0] ?? GLANCES[0][0]);

// TokenGauge runs for every answer, and this page is often left open.
const EVERY = 5 * 60_000;

export function GlanceRange() {
  return (
    <Chips
      label="Range of the figures"
      value={range()}
      options={GLANCES}
      onPick={(n) => {
        setRange(n);
        remember('remuda-overview-days', n);
      }}
    />
  );
}

function Tell(props: {
  label: string;
  dates: string[];
  figure?: Figure;
  value: string;
  note?: string;
  span?: number;
  to: Route;
  measure?: Measure;
}) {
  const detail = () => props.note ?? (props.figure ? changeText(props.figure.change) : '');
  const open = () => {
    setDays(range());
    if (props.measure) setMeasure(props.measure);
  };
  return (
    <a class="glance-fig" href={href(props.to)} onClick={open}>
      <span class="glance-label">
        {props.label}
        <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 12l8-8M5 4h7v7" /></svg>
      </span>
      <b>{props.value}</b>
      <small classList={{ delta: !!props.figure && 'by' in props.figure.change }}>{detail()}</small>
      <Show when={props.figure}>
        {(f) => <Spark dates={props.dates} values={f().trend} span={props.span} />}
      </Show>
    </a>
  );
}

const between = (days: string[]): JSX.Element =>
  days.length > 1 ? `${short(days[0])} to ${short(days[days.length - 1])}` : short(days[0]);

export function Glance() {
  const [spend, setSpend] = createSignal<SpendAnswer | null>(null);
  const [answered, setAnswered] = createSignal(0);
  const [requests, setRequests] = createSignal<RequestsAnswer | null>(null);
  const [failed, setFailed] = createSignal(false);
  const [beat, setBeat] = createSignal(0);
  let fetched = 0;
  const due = () => !document.hidden && Date.now() - fetched >= EVERY && setBeat(beat() + 1);
  onMount(() => {
    const timer = setInterval(due, 30_000);
    document.addEventListener('visibilitychange', due);
    onCleanup(() => {
      clearInterval(timer);
      document.removeEventListener('visibilitychange', due);
    });
  });
  let seq = 0;
  createEffect(
    on([range, beat], ([n]) => {
      const mine = ++seq;
      fetched = Date.now();
      const land = (r: SpendAnswer) => mine === seq && batch(() => (setAnswered(n), setSpend(r)));
      api<SpendAnswer>('/api/usage/spend', { days: asked(n) }).then(
        (r) => land(r),
        () => land({ unavailable: 'no answer' }),
      );
      api<RequestsAnswer>('/api/usage/requests', { days: REACH }).then(
        (r) => mine === seq && (setRequests(r), setFailed(false)),
        () => mine === seq && setFailed(true),
      );
    }),
  );

  const today = createMemo(() => new Date(now()).toDateString());
  const p = createMemo(() => periods(range(), new Date(today())));
  const within = () => GLANCES.find(([n]) => n === range())![1];
  const asking = () => !spend() || answered() < range();
  const spent = createMemo(() => {
    const e = asking() ? undefined : spend()?.export;
    return e ? spendFigures(e.rows, e.coversFrom, p()) : null;
  });
  const none = () => !!spent() && spent()!.tokens.value === 0 && spent()!.spend.value === 0;
  const missing = () => (asking() ? 'asking TokenGauge' : !spent() ? 'no answer from TokenGauge' : undefined);
  const noteOf = (k: 'spend' | 'tokens' | 'cache') => missing() ?? (none() ? emptyNote(spent()![k], `no use in ${within()}`) : undefined);
  const said = (text: () => string) => (missing() ? '-' : none() ? 'None' : text());
  const figure = (k: 'spend' | 'tokens' | 'cache') => (noteOf(k) ? undefined : spent()![k]);

  const asks = createMemo(() => (requests() ? requestFigure(requests()!.rows, p()) : null));
  const never = () => requests()?.rows.length === 0;
  const proxyNote = () => {
    if (failed()) return 'no answer';
    if (!requests()) return 'reading the log';
    if (never()) return store.s?.proxy?.enabled ? 'nothing has asked it yet' : 'the proxy is not in use';
    return emptyNote(asks()!, `none in ${within()}`);
  };
  const compared = () => {
    const f = [figure('spend'), figure('tokens'), figure('cache'), proxyNote() ? undefined : asks()];
    return f.some((x) => x && 'by' in x.change);
  };
  return (
    <section class="glance" aria-label={`The last ${within()}`}>
      <div class="glance-row">
        <Tell dates={p().days}
          label="Spend"
          figure={figure('spend')}
          value={said(() => {
            const s = spent()!.sum;
            return s.unpriced && s.usd === 0 ? 'Unpriced' : money(s.usd) + (s.unpriced ? '+' : '');
          })}
          note={noteOf('spend')}
          to={{ page: 'usage', tab: 'spend' }}
          measure="spend"
        />
        <Tell dates={p().days} label="Tokens" figure={figure('tokens')} value={said(() => compact(spent()!.tokens.value!))} note={noteOf('tokens')} to={{ page: 'usage', tab: 'spend' }} measure="tokens" />
        <Tell dates={p().days}
          label="Input from cache"
          figure={figure('cache')}
          value={said(() => (spent()!.cache.value === null ? '-' : percent(spent()!.cache.value!)))}
          note={noteOf('cache')}
          span={0.2}
          to={{ page: 'usage', tab: 'spend' }}
          measure="tokens"
        />
        <Tell dates={p().days}
          label="Proxy requests"
          figure={proxyNote() ? undefined : asks()!}
          value={failed() || !requests() ? '-' : never() || asks()!.value === 0 ? 'None' : compact(asks()!.value!)}
          note={proxyNote()}
          to={{ page: 'usage', tab: 'requests' }}
        />
      </div>
      <p class="glance-how">
        <Show when={compared()} fallback="Totals include today so far.">
          Changes compare {between(p().now)} with {between(p().before)}, excluding today. Dotted lines show today.
        </Show>
      </p>
    </section>
  );
}
