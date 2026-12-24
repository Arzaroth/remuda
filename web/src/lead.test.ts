import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { claim, lead, type Board } from './lead';

const board = (): Board => {
  const kept = new Map<string, string>();
  return { getItem: (k) => kept.get(k) ?? null, setItem: (k, v) => void kept.set(k, v) };
};

const until = (stop: AbortSignal) => new Promise<void>((done) => stop.addEventListener('abort', () => done()));

describe('lead', () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it('one tab holds the lease until it stops renewing it', () => {
    const b = board();
    expect(claim(b, 'a', 0)).toBe(true);
    expect(claim(b, 'b', 1000)).toBe(false);
    expect(claim(b, 'a', 5000)).toBe(true);
    expect(claim(b, 'b', 10999)).toBe(false);
    expect(claim(b, 'b', 11000)).toBe(true);
    expect(claim(b, 'a', 11001)).toBe(false);
  });

  it('a lease from a clock that ran ahead does not hold forever', () => {
    const b = board();
    claim(b, 'a', 1e9);
    expect(claim(b, 'b', 0)).toBe(true);
  });

  it('the next tab follows once the first is gone', async () => {
    const b = board();
    const first = vi.fn(until);
    const second = vi.fn(until);
    const close = lead(b, 'a', first);
    lead(b, 'b', second);
    await vi.advanceTimersByTimeAsync(20000);
    expect(first).toHaveBeenCalledTimes(1);
    expect(second).not.toHaveBeenCalled();
    close();
    await vi.advanceTimersByTimeAsync(8000);
    expect(second).toHaveBeenCalledTimes(1);
  });

  it('a tab that lost the lease stops following', async () => {
    const b = board();
    let stopped = false;
    lead(b, 'a', async (stop) => {
      await until(stop);
      stopped = true;
    });
    b.setItem('remuda-events-lead', `b ${Date.now() + 6000}`);
    await vi.advanceTimersByTimeAsync(2000);
    expect(stopped).toBe(true);
  });

  it('a stream the server refused for good is not asked for again', async () => {
    const follow = vi.fn(async () => {});
    lead(board(), 'a', follow);
    await vi.advanceTimersByTimeAsync(20000);
    expect(follow).toHaveBeenCalledTimes(1);
  });
});
