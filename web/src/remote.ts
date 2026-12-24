import type { Door, Remote } from './types';

export const EVERY = '0.0.0.0';

export function status(r: Remote): { text: string; tone: 'good' | 'bad' | 'muted' } {
  if (r.error) return { text: r.enabled ? `On, but nobody gets in: ${r.error}` : r.error, tone: 'bad' };
  if (!r.on) return { text: 'Off: the page answers this machine alone', tone: 'muted' };
  const down = r.doors.filter((d) => d.error);
  if (down.length) return { text: `On, but not listening on ${down.map((d) => d.address).join(', ')} yet`, tone: 'bad' };
  if (!r.doors.length) return { text: 'On, through a front end on this machine such as tailscale serve', tone: 'good' };
  return { text: `On, listening on ${r.doors.map((d) => d.address).join(', ')} port ${r.port}`, tone: 'good' };
}

// Why other machines may not get to an address the page listens on.
export function blocked(d: Door, port: number): string | null {
  if (d.error) return `Not listening: ${d.error}. remuda keeps trying.`;
  if (!d.firewall || d.firewall.open) return null;
  return d.firewall.open === false
    ? `${d.firewall.name} blocks port ${port}: other machines cannot open the page until it is opened.`
    : `${d.firewall.name} may keep some or all other machines off port ${port}: remuda cannot tell for sure without root. This opens it:`;
}

export type Choice = { address: string; label: string; checked: boolean };

// The addresses to pick from: the machine's own, any saved one it does not
// have now, and every one at once.
export function choices(r: Remote): Choice[] {
  const own = r.addresses.map((a) => ({ address: a.address, label: a.interface }));
  const away = r.listen
    .filter((ip) => ip !== EVERY && !own.some((a) => a.address === ip))
    .map((address) => ({ address, label: 'not on this machine now' }));
  return [...own, ...away, { address: EVERY, label: 'every IPv4 address' }].map((a) => ({
    ...a,
    checked: r.listen.includes(a.address),
  }));
}

export const picked = (r: Remote, address: string): string[] => {
  if (r.listen.includes(address)) return r.listen.filter((ip) => ip !== address);
  return address === EVERY ? [EVERY] : [...r.listen.filter((ip) => ip !== EVERY), address];
};

// Whether a change would shut out the very page that makes it. `host` is
// `location.host`, `https` whether a front end carried the page here.
export function cutsOff(r: Remote, change: Partial<Remote>, host: string, https: boolean): boolean {
  if (!r.here) return false;
  if (change.enabled === false) return true;
  if (change.names && !change.names.some((n) => host === n || host === `${n}:${r.port}`)) return true;
  const { listen } = change;
  if (https || !listen) return false;
  return r.listen.some((ip) => !listen.includes(ip) && (ip.includes(':') || !listen.includes(EVERY)));
}

export const mismatch = (password: string, again: string, shortest: number): string | null => {
  if ([...password].length < shortest) return `The password needs at least ${shortest} characters`;
  return password === again ? null : 'The two passwords differ';
};
