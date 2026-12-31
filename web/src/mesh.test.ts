import { describe, expect, it } from 'vitest';
import { moved, preview } from './mesh';

const order = ['server', 'desktop', 'local'];
const fallback = { connection: true, quota: false, unavailable: false };

describe('mesh priority', () => {
  it('moves a destination past its neighbors without mutating saved settings', () => {
    const next = moved(order, 2, 0);
    expect(next).toEqual(['local', 'server', 'desktop']);
    expect(moved(next, 0, 2)).toEqual(order);
    expect(order[0]).toBe('server');
  });

  it('simulates outages with independent and centralized logins', () => {
    expect(preview(order, fallback, 'offline').at(-1)).toMatch(/This machine handles/);
    expect(preview(order, fallback, 'offline', 'server').at(-1)).toMatch(/No destination/);
    expect(preview(order, fallback, 'connection').at(-1)).toMatch(/desktop handles/);
    expect(preview(order, { ...fallback, connection: false }, 'connection')).toContain('Stopped.');
  });

  it('requires explicit preflight fallback and never replays a stream', () => {
    for (const reason of ['quota', 'unavailable']) {
      expect(preview(order, fallback, reason)).toContain('Stopped.');
      const enabled = { ...fallback, [reason]: true };
      expect(preview(order, enabled, reason).at(-1)).toMatch(/desktop handles/);
      expect(preview(order, enabled, 'stream')[0]).toMatch(/No replay/);
    }
  });

  it('only skips local preflight failures if another destination follows', () => {
    for (const reason of ['quota', 'unavailable']) {
      const enabled = { ...fallback, [reason]: true };
      const attempt = ['This machine attempts the request without preflight.'];
      expect(preview(['local'], enabled, reason)).toEqual(attempt);
      expect(preview(order, enabled, reason, 'local')).toEqual(attempt);
      expect(preview(['local', 'server'], fallback, reason)).toEqual(['This machine attempts the request.']);
      expect(preview(['local', 'server'], enabled, reason).at(-1)).toBe('server handles the request.');
    }
  });

  it('stops at a failed final peer even when fallback is enabled', () => {
    const enabled = { ...fallback, quota: true, unavailable: true };
    for (const reason of ['offline', 'connection', 'quota', 'unavailable']) {
      expect(preview(['server'], enabled, reason).at(-1)).toBe('Stopped.');
    }
  });
});
