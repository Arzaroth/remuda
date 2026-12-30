/** The top of a chart's axis. `whole` keeps it and its half to whole numbers. */
export function niceMax(max: number, whole = false): number {
  if (max <= 0) return whole ? 2 : 1;
  const step = 10 ** Math.floor(Math.log10(max));
  const tops = (whole ? [1, 2, 2.5, 4, 5, 6, 8, 10, 20] : [1, 2, 2.5, 5, 10]).map((m) => m * step);
  return tops.find((t) => t >= max && (!whole || t % 2 === 0)) ?? 10 * step;
}

/** The middle of bar `i` of `n`, each in an equal share of the width, so none crosses an edge. */
export const bandX = (i: number, n: number, width: number) => ((i + 0.5) / Math.max(1, n)) * width;

export const bandAt = (x: number, n: number, width: number) => Math.max(0, Math.min(n - 1, Math.floor((x / width) * n)));

/**
 * The paths of a small line over days: up to yesterday, and on to today. A day
 * without a value leaves a gap, and one alone between gaps shows as a dot.
 */
export function sparkline(values: (number | null)[], w: number, h: number, span?: number, positions?: number[]) {
  const known = values.filter((v) => v !== null);
  const top = Math.max(...known);
  const low = span === undefined ? 0 : Math.max(0, Math.min(Math.min(...known), top - span));
  const size = Math.max(top - low, span ?? 0) || 1;
  const x = (i: number) => positions?.[i] ?? 2 + (values.length <= 1 ? 0.5 : i / (values.length - 1)) * (w - 4);
  const at = (v: number, i: number) => {
    return `${x(i).toFixed(1)} ${(h - 2 - ((v - low) / size) * (h - 4)).toFixed(1)}`;
  };
  const path = (from: number, to: number) => {
    let d = '';
    for (let i = from; i <= to; i++) {
      const v = values[i];
      if (v === null || v === undefined) continue;
      const joined = i > from && values[i - 1] !== null;
      const alone = !joined && (i === to || values[i + 1] === null);
      d += `${joined ? 'L' : 'M'}${at(v, i)}${alone ? 'h0' : ''}`;
    }
    return d;
  };
  let area = '';
  for (let i = 0; i < values.length; i++) {
    if (values[i] === null) continue;
    const start = i;
    while (i + 1 < values.length && values[i + 1] !== null) i++;
    if (i > start) area += `${path(start, i)}V${h}H${x(start).toFixed(1)}Z`;
  }
  const last = values.length - 1;
  return { area, past: path(0, last - 1), today: last > 0 && (values[last - 1] === null || values[last] === null) ? path(last, last) : path(Math.max(0, last - 1), last) };
}
