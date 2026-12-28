import { expect, it } from 'vitest';
import { createInspection } from './inspection';

it('keeps a pinned date through refresh and midnight until it leaves the window', () => {
  const chart = createInspection();
  const dates = ['2026-12-27', '2026-12-28'];
  chart.preview(dates[1]);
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

it('keeps a touch reading on blur without restoring the previous focus on leave', () => {
  const chart = createInspection();
  chart.select('2026-12-27');
  chart.preview('2026-12-28');
  chart.blur();
  expect(chart.current()).toBe('2026-12-28');
  chart.preview(null);
  expect(chart.current()).toBeNull();
});
