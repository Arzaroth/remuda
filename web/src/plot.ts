export type Point = [number, number];
export type Plot = { points: Point[]; dates?: string[] };

export function samePlot(a: Plot, b: Plot) {
  return !!a && a.points.length === b.points.length &&
    a.points.every(([x, y], i) => x === b.points[i][0] && Object.is(y, b.points[i][1]) && a.dates?.[i] === b.dates?.[i]);
}

export function transition(a: Plot, b: Plot) {
  const from = a.points.slice();
  const to = b.points.slice();
  if (!from.length || !to.length) return;
  if (a.dates && b.dates) {
    if (a.dates.length !== from.length) return;
    const start = a.dates.indexOf(b.dates[0]);
    if (start < 0 || !a.dates.slice(start).every((d, i) => d === b.dates![i])) return;
    for (let i = 0; i < start; i++) to.unshift(to[0]);
  }
  if (from.length > to.length) return;
  while (from.length < to.length) from.push(from[from.length - 1]);
  return (t: number): Point[] => {
    if (t <= 0) return a.points;
    if (t >= 1) return b.points;
    return to.map(([x, y], i) => [
      from[i][0] + (x - from[i][0]) * t,
      from[i][1] + (y - from[i][1]) * t,
    ]);
  };
}

export function path(points: Point[], smooth = false) {
  if (!points.length) return '';
  const pos = ([x, y]: Point) => `${x.toFixed(2)} ${y.toFixed(2)}`;
  if (points.length === 1) return 'M' + pos(points[0]) + 'h0';
  if (!smooth) return 'M' + points.map(pos).join('L');
  const slopes = points.slice(1).map(([x, y], i) => x === points[i][0] ? 0 : (y - points[i][1]) / (x - points[i][0]));
  const tangent = (i: number) => {
    const a = slopes[i - 1] ?? slopes[i];
    const b = slopes[i] ?? a;
    return a * b > 0 ? 2 * a * b / (a + b) : 0;
  };
  let line = 'M' + pos(points[0]);
  for (let i = 1; i < points.length; i++) {
    const [x, y] = points[i - 1];
    const [u, v] = points[i];
    const d = (u - x) / 3;
    line += 'C' + pos([x + d, y + tangent(i - 1) * d]) + ',' + pos([u - d, v - tangent(i) * d]) + ',' + pos(points[i]);
  }
  return line;
}
