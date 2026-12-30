import { createMemo, createSignal, createUniqueId, For, Index, Show } from 'solid-js';
import { brand } from '../brand';
import { plural } from '../format';
import { money } from '../spend';
import { now, store } from '../state';
import { remember, remembered } from '../storage';
import {
  accountKey,
  arrange,
  change,
  changed,
  changeText,
  cutShort,
  drift,
  FILTERS,
  metered,
  mixed,
  planLabel,
  modelRates,
  plans,
  rate,
  ratedWeeks,
  waiting,
  weekPlan,
  weights,
  type Filters,
  type ModelRate,
  type Order,
  type Shown,
  type Plan,
  type ValueAnswer,
  type Week,
} from '../value';
import { ChartRows, Trend } from './Charts';
import { ProviderIcon } from './ProviderIcon';

const iso = (ms: number) => {
  const d = new Date(ms);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
};
const factor = (w: number) => `×${w >= 0.995 && w <= 1.005 ? 1 : w.toFixed(2)}`;
const day = (ms: number) => new Date(ms).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });

function flags(w: Week): string {
  const out: string[] = [];
  if (w.open) out.push('so far');
  if (w.missingFinal) out.push('last observed usage · final reading unavailable');
  if (mixed(w)) out.push('plan changed during this week · no comparable rate');
  if (w.offer != null) out.push(`offer: use counted ×${w.offer}, so 1% buys more`);
  else if (w.weekOpenedAt != null) out.push('the part outside the offer');
  if (w.unsplit) out.push('an offer began or ended mid-week, with no reading to split it at');
  if (w.missingBaseline) out.push('weekly baseline unavailable after Fable reset');
  if (typeof w.baseline === 'number' && w.baseline > 0) out.push(`counted from ${w.baseline}%, where the meter stood`);
  if (w.excludedUsd && w.excludedUsd >= 0.01) out.push(`${money(w.excludedUsd)} before that reading excluded`);
  const days = cutShort(w);
  if (days != null) out.push(days < 1 ? 'reset the same day' : `reset after ${Math.round(days)} day${Math.round(days) === 1 ? '' : 's'}`);
  if (w.partial) out.push('the record starts mid-week');
  if (w.unpriced) out.push('some use has no price');
  if (w.unattributedUsd >= 0.01) out.push(`${money(w.unattributedUsd)} more no login claims`);
  return out.join(' · ');
}

const PERIODS: [number, string][] = [
  [1, '1 month'],
  [3, '3 months'],
  [6, '6 months'],
  [12, '1 year'],
  [0, 'All'],
];
const HIDE: [keyof Filters, string][] = [
  ['removed', 'Removed logins'],
  ['unclaimed', 'Weeks with unclaimed spend'],
  ['open', 'The week in progress'],
  ['incomplete', 'Incomplete weeks'],
  ['idle', 'Weeks with no spend'],
  ['cut', 'Weeks cut short by a reset'],
];
const ORDERS: [Order, string][] = [
  ['recent', 'Latest week first'],
  ['value', 'Best value first'],
  ['name', 'By name'],
];
const weeksText = (n: number) => `${n} week${n === 1 ? '' : 's'}`;
const names = (ps: Plan[]) => ps.map((p) => `${p.login} (${planLabel(p)})`).join(', ');

const share = (points: number, digits = 3) => `${points.toLocaleString(undefined, { maximumSignificantDigits: digits })}%`;

function rough(r: ModelRate): string | null {
  if (r.perDollar == null) return null;
  if (r.error == null) return 'Early estimate';
  const spread = 2 * r.error;
  if (spread <= 0.25 * r.perDollar) return null;
  return `Rough: ${share(Math.max(0, r.perDollar - spread), 2)} to ${share(r.perDollar + spread, 2)}`;
}

const moment = (ms: number) => new Date(ms).toLocaleString(undefined, { weekday: 'short', hour: 'numeric', minute: '2-digit' });

function ModelValue(props: { weeks: Week[]; rows: ModelRate[] }) {
  const rows = () => props.rows;
  const rated = createMemo(() => rows().filter((r) => r.perDollar != null));
  const reference = () => (rated().length > 1 ? rated().find((r) => r.perDollar! > 0) : undefined);
  const largest = () => Math.max(...rated().map((r) => r.perDollar!)) || 1;
  const moved = createMemo(() => drift(props.weeks));
  return (
    <div class="v-models">
      <div class="v-scroll">
        <table class="u-table">
          <caption>Estimated use of the shared weekly allowance</caption>
          <thead>
            <tr>
              <th>Model</th>
              <th>Week per $1</th>
              <Show when={reference()}><th>Relative use</th></Show>
              <th>Per 1%</th>
              <th class="v-spend">Matched spend</th>
            </tr>
          </thead>
          <tbody>
            <ChartRows each={rows()} by={(item) => item.model}>
              {(r) => (
                <tr>
                  <td>
                    {r().model}
                    <small class="v-compact">{money(r().usd)} in {plural(r().count, 'interval')}</small>
                    <Show when={rough(r())}>{(note) => <small>{note()}</small>}</Show>
                  </td>
                  <Show when={r().perDollar != null} fallback={<td class="u-note" colSpan={reference() ? 3 : 2}>Not enough data</td>}>
                    <td>
                      <div class="v-draw">
                        <span class="v-track" aria-hidden="true"><i style={{ width: `${(100 * r().perDollar!) / largest()}%` }} /></span>
                        <span class="v-pct">{share(r().perDollar!)}</span>
                      </div>
                    </td>
                    <Show when={reference()}>
                      {(ref) => <td>{r() === ref() ? 'Baseline' : factor(r().perDollar! / ref().perDollar!)}</td>}
                    </Show>
                    <td>{r().perDollar! > 0 ? money(1 / r().perDollar!) : '-'}</td>
                  </Show>
                  <td class="v-spend">
                    {money(r().usd)}
                    <small>{plural(r().count, 'interval')}</small>
                  </td>
                </tr>
              )}
            </ChartRows>
          </tbody>
        </table>
      </div>
      <Show when={moved()}>
        {(d) => (
          <p class="v-note v-moved">
            $1 of {d().model} used {share(d().earlier.perDollar)} of the week of {day(d().earlier.week.openedAt)} and{' '}
            {share(d().later.perDollar)} of the week of {day(d().later.week.openedAt)}. Those weeks were not on one scale: the
            allowance, the plan or the work may have changed, or the record missed activity. Models used in different weeks do
            not compare here.
          </p>
        )}
      </Show>
      <Show when={rated().length}>
        <p class="v-note">
          Lower percentages mean $1 at API prices uses less of this login's week.{' '}
          <Show when={reference()}>×2 means twice the baseline's weekly use for the same $1. </Show>
          Workload and activity the record missed move the estimates
          <Show when={!moved()}>
            , and a plan or limit that changed between weeks reads as a difference between the models used in them
          </Show>
          . Separate model limits are excluded.
        </p>
      </Show>
      <Show when={rows().some((r) => r.perDollar == null)}>
        <p class="v-note">A model needs two intervals, and enough spend of its own, apart from the models it runs beside, to move the week by two points.</p>
      </Show>
    </div>
  );
}

function jump(id: string) {
  const el = document.getElementById(id);
  el?.focus({ preventScroll: true });
  el?.scrollIntoView({ block: 'start', behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'instant' : 'smooth' });
}

function Comparison(props: { rows: Shown[]; id: string; order: Order; onOrder: (order: Order) => void }) {
  const rows = createMemo(() => props.rows.map(({ plan, periods, weeks }) => {
    const eligible = ratedWeeks(weeks);
    return {
      plan,
      label: periods.length > 1 ? `${periods.length} plan periods` : planLabel(plan),
      weeks,
      points: eligible.map((w) => ({ at: w.openedAt, value: w.usd / w.used })),
      value: rate(weeks, weeks.length),
    };
  }));
  const max = createMemo(() => Math.max(0, ...rows().flatMap((r) => r.points.map((p) => p.value))) || 1);
  const position = (v: number) => `${100 * v / max()}%`;
  return (
    <section class="u-card v-compare" id={props.id} tabIndex={-1} aria-label="Account comparison">
      <header>
        <h3>API value per 1% of weekly quota</h3>
        <label class="u-select">
          <span class="sr">Order</span>
          <select value={props.order} onChange={(e) => props.onOrder(e.currentTarget.value as Order)}>
            <For each={ORDERS}>{([id, label]) => <option value={id} selected={id === props.order}>{label}</option>}</For>
          </select>
        </label>
      </header>
      <p class="v-key">
        <span><i />Individual week</span>
        <span><i />Average weighted by quota used</span>
      </p>
      <ChartRows each={rows()} by={(item) => accountKey(item.plan)}>
        {(r, i) => (
          <button type="button" class="v-compare-row" onClick={() => jump(`${props.id}-${i()}`)} aria-controls={`${props.id}-${i()}`}>
            <ProviderIcon provider={r().plan.provider} size={22} />
            <span class="v-identity">
              <strong><span class="sr">{r().plan.provider} </span>{r().plan.login}</strong>
              <small>{r().label} · {day(r().weeks[0].openedAt)} to {r().weeks.at(-1)!.open ? 'now' : day(r().weeks.at(-1)!.endsAt)}</small>
            </span>
            <span class="v-scale" aria-hidden="true">
              <Show when={r().value !== null}>
                <span class="v-fill" style={{ width: position(r().value!) }} />
                <ChartRows each={r().points} by={(point) => point.at}>
                  {(p) => <i style={{ left: position(p().value) }} title={`${day(p().at)} · ${money(p().value)} per 1%`} />}
                </ChartRows>
                <i class="v-average" style={{ left: position(r().value!) }} />
              </Show>
            </span>
            <span class="v-amount">
              <strong>{r().value === null ? 'No rate' : money(r().value!)}</strong>
              <small>{weeksText(r().points.length)}</small>
            </span>
            <svg viewBox="0 0 16 16" aria-hidden="true"><path d="m6 3 5 5-5 5" /></svg>
          </button>
        )}
      </ChartRows>
      <p class="v-note">Higher values mean more API spend for the same share of quota. Select a row for its history.</p>
      <details class="v-method">
        <summary>Which weeks count?</summary>
        <p>Each account’s rate divides total API spend by total quota used across closed, priced weeks with usage. It excludes partial records, missing final readings, weeks spanning a plan change, offers and weeks with unpriced unclaimed use or more than 1% of the attributed spend unclaimed.</p>
        <p>Usage outside the machines TokenGauge syncs can make the rate look lower. Spend within a reset hour is prorated.</p>
      </details>
    </section>
  );
}

function SyncLag(props: { weeks: Week[]; until?: number | null }) {
  return (
    <Show when={waiting(props.weeks, props.until, now())}>
      {(at) => (
        <p class="v-note">
          Hours after {moment(at())} are left out: one of your machines has not reported to TokenGauge since, and what it
          spent then is not in the record. They come back once it reports, or after a week of silence.
        </p>
      )}
    </Show>
  );
}

function WeeklyTable(props: { weeks: Week[]; showPlan: boolean }) {
  return (
    <table class="u-table v-weeks">
      <thead>
        <tr>
          <th>Week</th>
          <th>Used</th>
          <th>Spent</th>
          <th>Per 1%</th>
          <th />
        </tr>
      </thead>
      <tbody>
        <For each={[...props.weeks].reverse()}>
          {(w) => (
            <tr>
              <td title={`${new Date(w.openedAt).toLocaleString()} to ${w.open ? 'now' : new Date(w.endsAt).toLocaleString()}`}>
                {day(w.openedAt)} to {w.open ? 'now' : day(w.endsAt)}
                <Show when={props.showPlan}><small class="v-meter">{weekPlan(w)}</small></Show>
              </td>
              <td>
                <span aria-hidden="true">Used</span>
                {w.missingBaseline ? '–' : `${w.used}%`}
                <Show when={metered(w)}>{(n) => <small class="v-meter">{n()}% on the meter</small>}</Show>
              </td>
              <td><span aria-hidden="true">Spent</span>{money(w.usd)}</td>
              <td><span aria-hidden="true">Per 1%</span>{w.usdPerPercent == null ? '-' : money(w.usdPerPercent)}</td>
              <td class="u-note">{flags(w)}</td>
            </tr>
          )}
        </For>
      </tbody>
    </table>
  );
}

export function Value(props: { answer: ValueAnswer; provider: string | null; login: string | null }) {
  const comparison = createUniqueId();
  const [onlyFable, setOnlyFable] = createSignal(false);
  const matches = (p: Plan) => (!props.provider || p.provider === props.provider) && (!props.login || p.login === props.login);
  const weekly = createMemo(() => plans(props.answer.weeks ?? []));
  const fable = createMemo(() => plans(props.answer.weeks ?? [], true).filter(matches));
  const scoped = () => onlyFable() && fable().length > 0;
  const shown = createMemo(() => scoped() ? fable() : weekly().filter(matches));
  const advertised = createMemo(() => {
    const out: Record<string, Record<string, number>> = {};
    for (const [id, shown] of Object.entries(store.s?.shown ?? {})) {
      const parts = shown.weighted.filter((c) => c.weighted).flatMap((c) => c.parts);
      if (parts.length) out[id] = Object.fromEntries(parts.map((p) => [p.name, p.weight]));
    }
    return out;
  });
  const measured = createMemo(() => weights(weekly(), advertised()));
  const [filters, setFilters] = createSignal<Filters>({ ...FILTERS, ...(remembered<Partial<Filters>>('remuda-value-filters') || {}) });
  const set = (patch: Partial<Filters>) => {
    const next = { ...filters(), ...patch };
    setFilters(next);
    remember('remuda-value-filters', next);
  };
  const view = createMemo(() => arrange(shown(), filters(), props.answer.logins, now()));
  const hidden = () => shown().reduce((n, p) => n + p.weeks.length, 0) - view().shown.reduce((n, s) => n + s.weeks.length, 0);
  const active = () => changed(filters());
  return (
    <>
      <Show when={fable().length}>
        <div class="chips" role="group" aria-label="Weekly allowance">
          <button type="button" class="chip" aria-pressed={!scoped()} onClick={() => setOnlyFable(false)}>All models</button>
          <button type="button" class="chip" aria-pressed={scoped()} onClick={() => setOnlyFable(true)}>Fable only</button>
        </div>
      </Show>
      <Show when={scoped()}>
        <p class="page-sub">Only Fable spend and its own weekly limit count here. A Fable reset starts this meter at 0%.</p>
      </Show>
      <Show
        when={shown().length}
        fallback={
          <p class="note">
            {props.answer.weeks?.length
              ? 'No week recorded for this CLI or login.'
              : 'No week has been recorded yet: TokenGauge 0.56 or later keeps them once they close.'}
          </p>
        }
      >
        <details class="v-filters">
          <summary class="chip" aria-pressed={active() > 0}>
            Filters{active() ? ` · ${active()}` : ''}
            <Show when={hidden()}> · {weeksText(hidden())} hidden</Show>
          </summary>
          <div class="v-panel">
            <div class="v-row">
              <div class="chips" role="group" aria-label="Period">
                <For each={PERIODS}>
                  {([months, text]) => (
                    <button type="button" class="chip" aria-pressed={filters().months === months} onClick={() => set({ months })}>
                      {text}
                    </button>
                  )}
                </For>
              </div>
              <label class="v-range">
                <span>Used at least</span>
                <input
                  type="range"
                  min="0"
                  max="100"
                  step="5"
                  value={filters().minUsed}
                  onInput={(e) => set({ minUsed: Number(e.currentTarget.value) })}
                />
                <output>{filters().minUsed}%</output>
              </label>
            </div>
            <div class="chips" role="group" aria-label="Hide">
              <span class="v-label">Hide</span>
              <For each={HIDE}>
                {([key, text]) => (
                  <button type="button" class="chip" aria-pressed={!!filters()[key]} onClick={() => set({ [key]: !filters()[key] })}>
                    {text}
                  </button>
                )}
              </For>
            </div>
            <Show when={active()}>
              <button type="button" class="u-link v-reset" onClick={() => set({ ...FILTERS, order: filters().order })}>
                Reset filters
              </button>
            </Show>
          </div>
        </details>
        <Show when={view().shown.length}>
          <Comparison rows={view().shown} id={comparison} order={filters().order} onOrder={(order) => set({ order })} />
        </Show>
        <Show when={!view().shown.length}>
          <p class="note">No week left with these filters.</p>
        </Show>
        <ChartRows each={view().shown} by={(item) => accountKey(item.plan)}>
          {(item, i) => {
            const p = () => item().plan;
            const multiple = () => item().periods.length > 1;
            const models = () => p().provider === 'claude' && !scoped() && item().periods.some((r) => !mixed(r.plan.weeks[0]));
            const summaries = createMemo(() => item().periods.map(({ plan, weeks }) => ({
              plan, weeks,
              ratio: change(weeks),
              rows: models() && !mixed(plan.weeks[0]) ? modelRates(weeks) : null,
              charted: weeks.filter((w) => !w.open && !w.partial && !w.unpriced && w.usdPerPercent != null),
            })));
            return (
              <section class="u-card v-history" tabIndex={-1} id={`${comparison}-${i()}`}>
                <h3 class="u-plan">
                  <ProviderIcon provider={p().provider} size={20} />
                  <span>{p().login}</span>
                  <small class="u-sub">{planLabel(p())}</small>
                  <Show when={measured().get(p())}>
                    {(w) => (
                      <small class="u-sub" title="The advertised weight and the weight measured over the last four whole weeks on this plan">
                        Weight {factor(w().advertised)} advertised, {factor(w().measured)} measured
                      </small>
                    )}
                  </Show>
                </h3>
                <Index each={summaries()}>
                  {(part) => (
                    <Show when={part().ratio != null || part().rows !== null || part().charted.length > 1}>
                      <Show when={multiple() || part().ratio != null}>
                        <p class="v-period">
                          <Show when={multiple()}>
                            {planLabel(part().plan)} · {day(part().weeks[0].openedAt)} to {part().weeks.at(-1)!.open ? 'now' : day(part().weeks.at(-1)!.endsAt)}
                          </Show>
                          <Show when={part().ratio != null}><span>Last week: {changeText(part().ratio!)}</span></Show>
                        </p>
                      </Show>
                      <Show when={part().rows}>
                        {(rates) => (
                          <Show when={rates().length} fallback={<p class="v-note">No matching hourly spend and weekly readings for this period.</p>}>
                            <ModelValue weeks={part().weeks} rows={rates()} />
                          </Show>
                        )}
                      </Show>
                      <Show when={part().charted.length > 1}>
                        <Trend title="API value per 1%"
                          dates={part().charted.map((w) => iso(w.openedAt))}
                          series={[{ id: p().login, label: 'Per 1%', color: brand(p().provider), values: part().charted.map((w) => w.usdPerPercent!) }]}
                          format={money}
                          label={`API dollars per percent of ${p().login}'s week on ${planLabel(part().plan)}`}
                        />
                      </Show>
                    </Show>
                  )}
                </Index>
                <Show when={models()}>
                  <SyncLag weeks={item().weeks} until={props.answer.matchedUntil} />
                </Show>
                <div class="v-scroll"><WeeklyTable weeks={item().weeks} showPlan={multiple()} /></div>
                <button class="u-link v-return" onClick={() => jump(comparison)}>Back to comparison</button>
                <Show when={item().hidden}>
                  <p class="v-hidden">{weeksText(item().hidden)} hidden by the filters</p>
                </Show>
              </section>
            );
          }}
        </ChartRows>
        <Show when={view().empty.length || view().gone.length}>
          <p class="v-hidden">
            <Show when={view().empty.length}>No week left to show for {names(view().empty)}. </Show>
            <Show when={view().gone.length}>
              Removed login{view().gone.length === 1 ? '' : 's'} hidden: {names(view().gone)}.
            </Show>
          </p>
        </Show>
      </Show>
    </>
  );
}
