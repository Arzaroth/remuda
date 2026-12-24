import { describe, expect, it } from 'vitest';
import { blocked, choices, cutsOff, EVERY, mismatch, picked, status } from './remote';
import type { Door, Remote } from './types';

const door = (d: Partial<Door> = {}): Door => ({
  address: '100.64.0.9',
  interface: 'tailscale0',
  error: null,
  firewall: null,
  ...d,
});

const remote = (r: Partial<Remote> = {}): Remote => ({
  enabled: true,
  on: true,
  error: null,
  password: true,
  shortest: 12,
  port: 7429,
  listen: ['100.64.0.9'],
  names: ['ranch', 'ranch.tail1.ts.net'],
  urls: [],
  addresses: [
    { interface: 'eth0', address: '192.168.1.9' },
    { interface: 'tailscale0', address: '100.64.0.9' },
  ],
  doors: [door()],
  sessions: 0,
  here: true,
  session: true,
  ...r,
});

describe('remote access', () => {
  it('says whether anyone can get in', () => {
    expect(status(remote())).toEqual({ text: 'On, listening on 100.64.0.9 port 7429', tone: 'good' });
    expect(status(remote({ on: false, enabled: false })).tone).toBe('muted');
    expect(status(remote({ on: false, error: 'set a password' })).text).toContain('nobody gets in');
    expect(status(remote({ doors: [door({ error: 'no address' })] }))).toMatchObject({ tone: 'bad' });
    expect(status(remote({ listen: [], doors: [] })).text).toContain('tailscale serve');
  });

  it('explains a closed port only when there may be one', () => {
    const fw = (open: boolean | null) => door({ firewall: { name: 'firewalld', open, commands: [] } });
    expect(blocked(door(), 7429)).toBeNull();
    expect(blocked(fw(true), 7429)).toBeNull();
    expect(blocked(fw(false), 7429)).toContain('firewalld blocks port 7429');
    expect(blocked(fw(null), 7429)).toContain('may keep');
    expect(blocked(door({ error: 'no address' }), 7429)).toContain('keeps trying');
  });

  it('offers every address, a saved one that is away included', () => {
    const list = choices(remote({ listen: ['100.64.0.9', '10.0.0.1'] }));
    expect(list.map((c) => [c.address, c.checked])).toEqual([
      ['192.168.1.9', false],
      ['100.64.0.9', true],
      ['10.0.0.1', true],
      [EVERY, false],
    ]);
  });

  it('listens on every address or on chosen ones, never both', () => {
    expect(picked(remote(), '192.168.1.9')).toEqual(['100.64.0.9', '192.168.1.9']);
    expect(picked(remote(), '100.64.0.9')).toEqual([]);
    expect(picked(remote(), EVERY)).toEqual([EVERY]);
    expect(picked(remote({ listen: [EVERY] }), '192.168.1.9')).toEqual(['192.168.1.9']);
  });

  it('knows which changes would shut out the page making them', () => {
    const host = 'ranch:7429';
    const cuts = (change: Partial<Remote>, https = false, r = remote()) => cutsOff(r, change, https ? r.names[1] : host, https);
    expect(cuts({ enabled: false })).toBe(true);
    expect(cuts({ names: ['ranch.tail1.ts.net'] })).toBe(true);
    expect(cuts({ names: ['ranch'] })).toBe(false);
    expect(cuts({ listen: ['192.168.1.9'] })).toBe(true);
    expect(cuts({ listen: ['192.168.1.9'] }, true)).toBe(false);
    expect(cuts({ listen: ['100.64.0.9', '192.168.1.9'] })).toBe(false);
    expect(cuts({ listen: [EVERY] })).toBe(false);
    expect(cuts({ listen: [EVERY] }, false, remote({ listen: ['fd7a::1'] }))).toBe(true);
    expect(cuts({ enabled: false }, false, remote({ here: false }))).toBe(false);
  });

  it('checks a new password before sending it', () => {
    expect(mismatch('short', 'short', 12)).toContain('12 characters');
    expect(mismatch('correct horse', 'correct house', 12)).toContain('differ');
    expect(mismatch('correct horse', 'correct horse', 12)).toBeNull();
  });
});
