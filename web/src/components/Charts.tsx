import { createEffect, createMemo, createSignal, createUniqueId, For, Index, onCleanup, onMount, Show } from 'solid-js';
import { createInspection } from '../inspection';
import { bandAt, bandX, niceMax, sparkline } from '../scale';

export type Series = { id: string; label: string; color: string; values: number[] };

const H = 220;
const PAD = { top: 12, right: 12, bottom: 24, left: 56 };
const DATE_W = 52;

export const short = (d: string) => new Date(`${d}T12:00:00`).toLocaleDateString(undefined, { month: 'short', day: 'numeric' });

export function onChartDismiss(figure: HTMLElement, dismiss: () => void) {
  const outside = (e: PointerEvent) => {
    if (e.isPrimary && !figure.contains(e.target as Node)) dismiss();
  };
  const escape = (e: KeyboardEvent) => {
    if (e.key === 'Escape') dismiss();
  };
  document.addEventListener('pointerdown', outside);
  document.addEventListener('keydown', escape);
  onCleanup(() => {
    document.removeEventListener('pointerdown', outside);
    document.removeEventListener('keydown', escape);
  });
}

export function observeChart(element: () => HTMLElement, resize: (width: number) => void, dismiss: () => void, min: number) {
  onMount(() => {
    const figure = element();
    const seen = new ResizeObserver(([e]) => resize(Math.max(min, Math.round(e.contentRect.width))));
    seen.observe(figure);
    onCleanup(() => seen.disconnect());
    onChartDismiss(figure, dismiss);
  });
}

function Frame(props: {
  w: number;
  onWidth: (w: number) => void;
  dates: string[];
  max: number;
  format: (v: number) => string;
  label: string;
  band?: boolean;
  series: Series[];
  totals?: number[];
  axis?: (n: number) => string;
  children: any;
}) {
  const plotW = () => props.w - PAD.left - PAD.right;
  const plotH = H - PAD.top - PAD.bottom;
  const picked = createInspection();
  createEffect(() => picked.retain(props.dates));
  const last = () => props.dates.length - 1;
  const index = createMemo(() => {
    const date = picked.current();
    return date === null ? -1 : props.dates.indexOf(date);
  });
  const inspecting = () => index() >= 0;
  const day = () => (inspecting() ? index() : last());
  const tipInset = (distance: number) => `min(${distance + 36}px, 100% - var(--tip))`;
  const rows = createMemo(() => props.series.filter((s) => s.values[day()] > 0));
  const readout = () => {
    const i = day();
    if (i < 0) return '';
    const parts = rows().map((s) => `${s.label} ${props.format(s.values[i])}`);
    if (props.totals) parts.unshift(`Total ${props.format(props.totals[i])}`);
    return [short(props.dates[i]), ...(parts.length ? parts : [props.format(0)])].join(', ');
  };
  let figure!: HTMLElement;
  observeChart(() => figure, props.onWidth, () => picked.select(null), 240);
  const ticks = () => [0, 0.5, 1].map((f) => f * props.max);
  const roomy = () => !!props.band && plotW() / Math.max(1, props.dates.length) >= DATE_W;
  const ends = () => {
    const n = props.dates.length;
    if (roomy()) return props.dates.map((_, i) => i);
    if (n <= 2) return props.dates.map((_, i) => i);
    return [0, Math.floor((n - 1) / 2), n - 1];
  };
  const x = (i: number) =>
    PAD.left +
    (props.band
      ? bandX(i, props.dates.length, plotW())
      : props.dates.length <= 1
        ? plotW() / 2
        : (i / (props.dates.length - 1)) * plotW());
  const anchor = (i: number) => (roomy() ? 'middle' : i === 0 ? 'start' : i === props.dates.length - 1 ? 'end' : 'middle');
  let svg!: SVGSVGElement;
  const move = (e: PointerEvent) => {
    const box = svg.getBoundingClientRect();
    const at = ((e.clientX - box.left) / box.width) * props.w;
    const n = props.dates.length;
    if (n === 0) return;
    const i = props.band ? bandAt(at - PAD.left, n, plotW()) : Math.round(((at - PAD.left) / plotW()) * (n - 1));
    picked.preview(props.dates[Math.max(0, Math.min(n - 1, i))]);
  };
  return (
    <figure class="chart inspectable" ref={figure}>
      <Show when={last() >= 0}>
        <input
          class="sr"
          type="range"
          min="0"
          max={last()}
          value={day()}
          aria-label={props.label}
          aria-valuetext={readout()}
          onFocus={() => picked.select(props.dates[day()])}
          onBlur={picked.blur}
          onInput={(e) => picked.select(props.dates[e.currentTarget.valueAsNumber])}
        />
      </Show>
      <svg
        ref={svg}
        viewBox={`0 0 ${props.w} ${H}`}
        height={H}
        role="img"
        aria-label={props.label}
        {...picked.pointers(move)}
      >
        <For each={ticks()}>
          {(t) => {
            const y = () => PAD.top + plotH - (t / props.max) * plotH;
            return (
              <>
                <line class="grid" x1={PAD.left} x2={props.w - PAD.right} y1={y()} y2={y()} />
                <text class="axis" x={PAD.left - 8} y={y() + 4} text-anchor="end">
                  {(props.axis ?? props.format)(t)}
                </text>
              </>
            );
          }}
        </For>
        <For each={ends()}>
          {(i) => (
            <text class="axis" x={x(i)} y={H - 6} text-anchor={anchor(i)}>
              {props.dates[i] ? short(props.dates[i]) : ''}
            </text>
          )}
        </For>
        <Show when={inspecting()}>
          <Show when={props.band} fallback={<line class="cross" x1={x(day())} x2={x(day())} y1={PAD.top} y2={PAD.top + plotH} />}>
            <rect
              class="chart-band"
              x={x(day()) - plotW() / props.dates.length / 2}
              y={PAD.top}
              width={plotW() / props.dates.length}
              height={plotH}
              rx="5"
            />
          </Show>
        </Show>
        {props.children}
        <Show when={inspecting() && !props.band}>
          <For each={props.series}>
            {(s) => <circle class="now-dot" cx={x(day())} cy={PAD.top + plotH * (1 - s.values[day()] / props.max)} r="4" fill={s.color} />}
          </For>
        </Show>
      </svg>
      <Show when={inspecting()}>
        <div
          class="chart-tip"
          aria-hidden="true"
          style={{
            left: x(day()) < props.w / 2 ? tipInset(x(day())) : 'auto',
            right: x(day()) >= props.w / 2 ? tipInset(props.w - x(day())) : 'auto',
          }}
        >
          <b>
            {short(props.dates[day()])}
            <Show when={props.totals}>{(totals) => <span>{props.format(totals()[day()])}</span>}</Show>
          </b>
          <For each={rows()} fallback={!props.totals && props.format(0)}>
            {(s) => (
              <span class="tip-row">
                <i style={{ background: s.color }} />
                {s.label}
                <em>{props.format(s.values[day()])}</em>
              </span>
            )}
          </For>
        </div>
      </Show>
    </figure>
  );
}

/** Lines over days, one per series, the area under each tinted. */
export function LineChart(props: { dates: string[]; series: Series[]; format: (v: number) => string; label: string }) {
  const [w, setW] = createSignal(640);
  const max = createMemo(() => niceMax(Math.max(0, ...props.series.flatMap((s) => s.values))));
  const plotH = H - PAD.top - PAD.bottom;
  const point = (i: number, v: number) => {
    const n = props.dates.length;
    const plotW = w() - PAD.left - PAD.right;
    const x = PAD.left + (n <= 1 ? plotW / 2 : (i / (n - 1)) * plotW);
    return `${x.toFixed(1)},${(PAD.top + plotH - (v / max()) * plotH).toFixed(1)}`;
  };
  const line = (s: Series) => s.values.map((v, i) => point(i, v)).join(' ');
  const area = (s: Series) =>
    `${point(0, 0)} ${line(s)} ${point(s.values.length - 1, 0)}`;
  return (
    <Frame
      w={w()}
      onWidth={setW}
      dates={props.dates}
      max={max()}
      format={props.format}
      label={props.label}
      series={props.series}
    >
      <For each={props.series}>
        {(s) => (
          <>
            <polygon class="area" points={area(s)} style={{ fill: s.color }} />
            <polyline class="line" points={line(s)} style={{ stroke: s.color }} />
          </>
        )}
      </For>
    </Frame>
  );
}

/** One bar per day, its series stacked. */
export function StackedBars(props: { dates: string[]; series: Series[]; format: (v: number) => string; label: string; whole?: boolean; highlight?: string | null; axis?: (v: number) => string }) {
  const [w, setW] = createSignal(640);
  const totals = createMemo(() => props.dates.map((_, i) => props.series.reduce((a, s) => a + (s.values[i] ?? 0), 0)));
  const max = createMemo(() => niceMax(Math.max(0, ...totals()), props.whole));
  const plotW = () => w() - PAD.left - PAD.right;
  const plotH = H - PAD.top - PAD.bottom;
  const slot = () => plotW() / Math.max(1, props.dates.length);
  const width = () => Math.min(52, slot() * 0.68);
  const x = (i: number) => PAD.left + bandX(i, props.dates.length, plotW());
  return (
    <Frame
      w={w()}
      onWidth={setW}
      dates={props.dates}
      max={max()}
      format={props.format}
      totals={totals()}
      axis={props.axis}
      label={props.label}
      band
      series={props.series}
    >
      <For each={props.dates}>
        {(_, i) => {
          const parts = () => {
            let base = 0;
            return props.series
              .filter((s) => (s.values[i()] ?? 0) > 0)
              .map((s) => {
                const h = (s.values[i()] / max()) * plotH;
                const y = PAD.top + plotH - base - h;
                base += h;
                return { s, y, h };
              });
          };
          return (
            <g class="day-stack" style={{ 'transform-origin': `center ${H - PAD.bottom}px`, 'animation-delay': `${i() * 140 / props.dates.length}ms` }}>
              <Index each={parts()}>
                {(p) => (
                  <rect
                    class="bar"
                    classList={{ faded: props.highlight != null && props.highlight !== p().s.id }}
                    x={x(i()) - width() / 2}
                    y={p().y + Math.min(1.5, p().h / 4)}
                    width={width()}
                    height={p().h - Math.min(1.5, p().h / 4)}
                    rx={Math.min(4, width() / 4)}
                    style={{ fill: p().s.color }}
                  />
                )}
              </Index>
            </g>
          );
        }}
      </For>
    </Frame>
  );
}

export type Part = { label: string; color: string; value: number; shown: string };

/** One bar split by share, with its legend under it. */
export function SplitBar(props: { parts: Part[]; label: string }) {
  const sum = () => props.parts.reduce((a, p) => a + p.value, 0);
  return (
    <div class="split" role="group" aria-label={props.label}>
      <div class="split-bar">
        <For each={props.parts.filter((p) => p.value > 0)}>
          {(p) => <span title={`${p.label}: ${p.shown}`} style={{ 'flex-grow': p.value, background: p.color }} />}
        </For>
        <Show when={sum() === 0}>
          <span class="none" />
        </Show>
      </div>
      <ul class="legend">
        <For each={props.parts}>
          {(p) => (
            <li>
              <i style={{ background: p.color }} />
              {p.label}
              <b>{p.shown}</b>
            </li>
          )}
        </For>
      </ul>
    </div>
  );
}

export function Legend(props: { series: Series[] }) {
  return (
    <ul class="legend">
      <For each={props.series}>
        {(s) => (
          <li>
            <i style={{ background: s.color }} />
            {s.label}
          </li>
        )}
      </For>
    </ul>
  );
}

/** A legend whose entries switch their series off and on. */
export function Toggles(props: {
  ref: HTMLDivElement;
  label: string;
  series: Series[];
  hidden: ReadonlySet<string>;
  onToggle: (id: string) => void;
  highlight: ReturnType<typeof createInspection<string>>;
}) {
  const of = (id: string) => props.series.find((s) => s.id === id);
  return (
    <div class="toggles" role="group" aria-label={props.label} ref={props.ref}>
      <For each={props.series.map((s) => s.id)}>
        {(id) => (
          <button
            type="button"
            aria-pressed={!props.hidden.has(id)}
            onPointerEnter={(e) => e.pointerType === 'mouse' && props.highlight.preview(id)}
            onPointerLeave={(e) => e.pointerType === 'mouse' && props.highlight.preview(null)}
            onFocus={(e) => e.currentTarget.matches(':focus-visible') && props.highlight.select(id)}
            onBlur={props.highlight.blur}
            onClick={() => props.onToggle(id)}
          >
            <i style={{ '--key': of(id)?.color }} />
            {of(id)?.label}
          </button>
        )}
      </For>
    </div>
  );
}

/** A small line over days, today's part dashed. `span` is the least the scale covers; without it the line starts at zero. */
export function Spark(props: { values: (number | null)[]; span?: number }) {
  const shade = createUniqueId();
  const lines = createMemo(() => sparkline(props.values, 200, 44, props.span));
  return (
    <svg class="spark" viewBox="0 0 200 44" preserveAspectRatio="none" aria-hidden="true">
      <defs>
        <linearGradient id={shade} x2="0" y2="1">
          <stop stop-color="currentColor" stop-opacity=".24" />
          <stop offset="1" stop-color="currentColor" stop-opacity=".015" />
        </linearGradient>
      </defs>
      <path fill={`url(#${shade})`} d={lines().area} />
      <path class="line" d={lines().past} />
      <path class="line ahead" d={lines().today} />
    </svg>
  );
}
