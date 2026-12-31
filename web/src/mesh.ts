export type Fallback = { connection: boolean; quota: boolean; unavailable: boolean };

export type Peer = {
  name: string;
  url: string;
  pinned: boolean;
  ms: number | null;
  error: string | null;
  capabilities: {
    providers: string[];
    aliases: string[];
    models: [string, string][];
    formats: string[];
    fallback: boolean;
    version: string;
    route: string[] | null;
  } | null;
};

export type Settings = {
  order: string[];
  peers: Peer[];
  incoming: Record<string, boolean>;
  version: string;
  fallback: Fallback;
  log: { at: number; destination: string; outcome: string }[];
};

export function moved(order: string[], from: number, to: number) {
  const result = [...order];
  const [name] = result.splice(from, 1);
  result.splice(to, 0, name);
  return result;
}

export function preview(order: string[], fallback: Fallback, scenario: string, login = '') {
  const steps: string[] = [];
  const eligible = order.filter((n) => !login || n === login);
  for (const [i, name] of eligible.entries()) {
    const target = name === 'local' ? 'This machine' : name;
    const more = name !== order.at(-1);
    if (name !== 'local' && (scenario === 'offline' || (i === 0 && scenario === 'connection'))) {
      steps.push(target + ' unreachable');
      if (more && fallback.connection) continue;
    } else if (i === 0 && (scenario === 'quota' || scenario === 'unavailable')) {
      if (!more && name === 'local') return [...steps, 'This machine attempts the request without preflight.'];
      if (name === 'local' && !fallback[scenario]) return [...steps, 'This machine attempts the request.'];
      steps.push(target + (scenario === 'quota' ? ' out of quota' : ' unavailable'));
      if (more && fallback[scenario]) continue;
    } else if (scenario === 'stream') {
      steps.push(target + ' interrupted the stream. No replay.');
    } else {
      steps.push(target + ' handles the request.');
      return steps;
    }
    return [...steps, 'Stopped.'];
  }
  return [...steps, 'No destination left.'];
}
