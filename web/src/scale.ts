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
