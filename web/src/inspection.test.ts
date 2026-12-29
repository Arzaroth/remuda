import { expect, it, vi } from 'vitest';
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

function gesture() {
  const chart = createInspection<number>();
  const events = chart.pointers((e) => chart.preview(e.clientX));
  const capture = vi.fn();
  const point = (pointerId: number, clientX: number, pointerType = 'touch', isPrimary = true) =>
    ({ pointerId, clientX, pointerType, isPrimary, currentTarget: { setPointerCapture: capture } }) as unknown as PointerEvent;
  return { chart, events, point, capture };
}

it('only the first contact can move, cancel or pin an active reading', () => {
  const { chart, events, point, capture } = gesture();
  const first = point(1, 10);
  const second = point(2, 20, 'touch', false);
  events.onPointerDown(first);
  events.onPointerDown(second);
  events.onPointerMove(second);
  events.onPointerMove(point(3, 30, 'mouse'));
  expect(chart.current()).toBe(10);
  events.onPointerUp(second);
  events.onPointerLeave(second);
  events.onPointerCancel(second);
  events.onLostPointerCapture(second);
  events.onPointerMove(point(1, 15));
  expect(chart.current()).toBe(15);
  events.onPointerUp(first);
  events.onPointerMove(second);
  events.onPointerUp(second);
  events.onPointerLeave(first);
  expect(chart.current()).toBe(15);
  expect(capture.mock.calls).toEqual([[1]]);
});

it('releases a cancelled contact and restores mouse hover without reviving dismissed gestures', () => {
  const { chart, events, point } = gesture();
  const first = point(1, 10);
  const pen = point(2, 20, 'pen');
  const mouse = point(3, 30, 'mouse');
  events.onPointerDown(first);
  events.onPointerCancel(first);
  expect(chart.current()).toBeNull();
  events.onPointerDown(pen);
  events.onPointerUp(pen);
  events.onPointerMove(mouse);
  expect(chart.current()).toBe(30);
  events.onPointerLeave(mouse);
  expect(chart.current()).toBe(20);
  events.onPointerDown(first);
  events.onLostPointerCapture(first);
  expect(chart.current()).toBe(20);
  events.onPointerDown(first);
  chart.select(null);
  events.onPointerMove(first);
  events.onPointerUp(first);
  expect(chart.current()).toBeNull();
});
