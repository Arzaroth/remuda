import { createSignal } from 'solid-js';
import { tokenIn } from './hash';
import { frames, isChange } from './sse';
import { ask, share } from './token';

const fromHash = tokenIn(location.hash);
if (fromHash) history.replaceState(null, '', location.pathname + location.search);

function keep(t: string) {
  try {
    sessionStorage.setItem('remuda-token', t);
  } catch {}
}

function kept() {
  try {
    return sessionStorage.getItem('remuda-token') ?? '';
  } catch {
    return '';
  }
}

let token = fromHash || kept();
const works = (t: string) =>
  fetch('/api/token', { headers: { 'X-Remuda-Token': t } }).then(
    (r) => r.ok,
    () => false,
  );
const channel = new BroadcastChannel('remuda-token');
// A session's cookie needs no token, and the browser sends it by itself.
const found = async () => ((await works('')) ? '' : ask(channel, 1000, works));
const ready = (token ? Promise.resolve() : found().then((t) => (token = t))).then(() => {
  if (!token) return;
  keep(token);
  share(channel, token);
});

const [signInAsked, setSignInAsked] = createSignal(false);
export { signInAsked };

export async function signIn(password: string) {
  const r = await fetch('/sign-in', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ password }),
  });
  const data = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(data.error || r.statusText);
}

export async function signOut() {
  await api('/api/session/end', {});
  location.reload();
}

export async function api<T = any>(path: string, body?: unknown): Promise<T> {
  await ready;
  const init: RequestInit & { headers: Record<string, string> } = { headers: { 'X-Remuda-Token': token } };
  if (body !== undefined) {
    init.method = 'POST';
    init.headers['Content-Type'] = 'application/json';
    init.body = JSON.stringify(body);
  }
  const r = await fetch(path, init);
  const data = await r.json().catch(() => ({}));
  if (r.status === 401 && data.signIn) setSignInAsked(true);
  if (!r.ok) throw new Error(data.error || r.statusText);
  return data;
}

/** `missed` says that the stream was down, and what changed meanwhile is told late. */
export async function follow(changed: (missed: boolean) => void, stop?: AbortSignal) {
  await ready;
  let wait = 1000;
  let again = false;
  while (!stop?.aborted) {
    try {
      const r = await fetch('/api/events', { headers: { 'X-Remuda-Token': token }, signal: stop });
      if (r.status === 401) {
        // The session ended: every tab reloads the state and asks to sign in.
        if ((await r.json().catch(() => ({}))).signIn) changed(true);
        return;
      }
      if (r.ok && r.body) {
        wait = 1000;
        if (again) changed(true);
        again = true;
        const events = r.body.pipeThrough(new TextDecoderStream()).getReader();
        for (let buf = '', chunk; !(chunk = await events.read()).done; ) {
          const { whole, rest } = frames(buf + chunk.value);
          buf = rest;
          if (whole.some(isChange)) changed(false);
        }
      }
    } catch {}
    await new Promise((done) => setTimeout(done, wait));
    wait = Math.min(wait * 2, 30000);
  }
}
