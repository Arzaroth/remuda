import { expect, it } from 'vitest';
import { createInspection } from './inspection';

it('keeps a pinned date through refresh and midnight until it leaves the window', () => {
  const chart = createInspection();
  const dates = ['2026-12-27', '2026-12-28'];
  chart.preview(dates[1]);
  chart.pin();
  chart.retain([...dates]);
  expect(chart.current()).toBe(dates[1]);
  chart.retain([dates[1], '2026-12-29']);
  expect(chart.current()).toBe(dates[1]);
  chart.retain(['2026-12-29']);
  expect(chart.current()).toBeNull();
  chart.retain(dates);
  expect(chart.current()).toBeNull();
});

it('restores a focused date or series after a preview, unless it has disappeared', () => {
  const legend = createInspection();
  legend.select('one');
  legend.preview('two');
  expect(legend.current()).toBe('two');
  legend.preview(null);
  expect(legend.current()).toBe('one');
  legend.preview('two');
  legend.retain(['two']);
  expect(legend.current()).toBe('two');
  legend.preview(null);
  expect(legend.current()).toBeNull();
});

it('lets keyboard input take over a preview and dismissal clear both readings', () => {
  const chart = createInspection();
  chart.preview('2026-12-27');
  chart.select('2026-12-28');
  expect(chart.current()).toBe('2026-12-28');
  chart.preview('2026-12-29');
  chart.select(null);
  expect(chart.current()).toBeNull();
});

it('shows an unfinished gesture through blur and cancels it without pinning', () => {
  const chart = createInspection();
  chart.select('2026-12-27');
  chart.preview('2026-12-28');
  chart.blur();
  expect(chart.current()).toBe('2026-12-28');
  chart.preview(null);
  expect(chart.current()).toBeNull();
});

it('restores a tap after mouse hover and clears it on dismissal, even during a preview', () => {
  const chart = createInspection();
  chart.select('2026-12-26');
  chart.preview('2026-12-27');
  chart.pin();
  chart.blur();
  chart.preview('2026-12-28');
  expect(chart.current()).toBe('2026-12-28');
  chart.preview(null);
  expect(chart.current()).toBe('2026-12-27');
  chart.preview('2026-12-29');
  chart.select(null);
  chart.preview(null);
  expect(chart.current()).toBeNull();
});

it('replaces a pin only on a completed tap and forgets it when the forecast moves past it', () => {
  const chart = createInspection<number>();
  chart.preview(0);
  chart.pin();
  chart.preview(10);
  chart.preview(null);
  expect(chart.current()).toBe(0);
  chart.preview(20);
  chart.pin();
  chart.preview(30);
  chart.retain((at) => at >= 25);
  expect(chart.current()).toBe(30);
  chart.preview(null);
  chart.retain((at) => at >= 0);
  expect(chart.current()).toBeNull();
});
