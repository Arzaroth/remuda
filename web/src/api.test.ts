import { afterEach, expect, it, vi } from 'vitest';

afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

const stream = (text: string) => new Response(new Blob([text]).stream());

it('tells a change apart from what was missed while the stream was down', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout'] });
  const answers = [stream('data: changed\n\n'), new Response(null, { status: 503 }), stream(''), new Response(null, { status: 401 })];
  vi.stubGlobal('fetch', async (path: string) => (path === '/api/events' ? answers.shift()! : new Response('{}')));
  vi.stubGlobal('location', { hash: '', pathname: '/', search: '' });
  vi.stubGlobal('sessionStorage', { getItem: () => 'token', setItem: () => {} });
  const { follow } = await import('./api');
  const told: boolean[] = [];
  const over = follow((missed) => told.push(missed));
  await vi.waitFor(async () => {
    await vi.advanceTimersByTimeAsync(5000);
    expect(answers).toEqual([]);
  });
  await over;
  expect(told).toEqual([false, true]);
});
