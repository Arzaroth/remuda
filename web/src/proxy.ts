import { createSignal } from 'solid-js';
import type { Proxy, ProxyKey } from './types';

// Share the selected id across Routing and API proxy, never the secret.
// A removed key must not implicitly switch the copy actions to another key.
export const [picked, setPicked] = createSignal<string | null>(null);
export const scopeAliases = (s: NonNullable<ProxyKey['scope']>) => s.aliases ?? (s.alias ? [s.alias] : []);
export const scopeLabel = (s: NonNullable<ProxyKey['scope']>) =>
  scopeAliases(s).join(', ') + (s.fallback ? ', others to ' + s.fallback : '') + ' / ' + s.policy;
export const keyLabel = (k: ProxyKey) => k.name + ' · ' + (k.scope ? scopeLabel(k.scope) : 'unrestricted');

export type Protocol = 'openai' | 'claude' | 'gemini';

export const PROTOCOLS: { id: Protocol; name: string; format: string }[] = [
  { id: 'openai', name: 'OpenAI', format: 'OpenAI-compatible format' },
  { id: 'claude', name: 'Claude', format: 'Anthropic-compatible format' },
  { id: 'gemini', name: 'Gemini', format: 'Gemini GenerateContent API' },
];

export const baseUrl = (p: Proxy, protocol: Protocol) => protocol === 'openai' ? p.baseUrls.openai : p.baseUrls.claude;

export function geminiNeedsHttps(p: Proxy): boolean {
  const url = new URL(baseUrl(p, 'gemini'));
  return url.protocol === 'http:' && !['localhost', '127.0.0.1', '[::1]'].includes(url.hostname);
}

const ENV: Record<Protocol, [string, string]> = {
  openai: ['OPENAI_BASE_URL', 'OPENAI_API_KEY'],
  claude: ['ANTHROPIC_BASE_URL', 'ANTHROPIC_API_KEY'],
  gemini: ['GOOGLE_GEMINI_BASE_URL', 'GEMINI_API_KEY'],
};

export const exports = (p: Proxy, protocol: Protocol, key: string) => {
  const [url, secret] = ENV[protocol];
  return `export ${url}="${baseUrl(p, protocol)}"\nexport ${secret}="${key}"`;
};

export const masked = (key: string) => '•'.repeat(Math.min(Math.max(key.length, 8), 24));

export function status(p: Proxy): { text: string; tone: 'good' | 'bad' | 'muted' } {
  if (p.running !== null && p.publicUrl)
    return { text: `Listening on port ${p.running}. Clients use ${p.publicUrl}`, tone: 'good' };
  if (p.running !== null && p.lan && p.host)
    return { text: `Listening on every interface, port ${p.running}; other machines use ${p.host}`, tone: 'good' };
  if (p.running !== null && p.lan)
    return {
      text: `Listening on every interface, port ${p.running}; this machine's LAN address was not found, so the URLs below say 127.0.0.1`,
      tone: 'bad',
    };
  if (p.running !== null) return { text: `Listening on 127.0.0.1:${p.running}`, tone: 'good' };
  if (p.enabled && p.error) return { text: p.error, tone: 'bad' };
  if (p.enabled) return { text: 'Starting', tone: 'muted' };
  return { text: 'Off', tone: 'muted' };
}

export function blocked(p: Proxy): string | null {
  const f = p.firewall;
  if (!p.lan || p.running === null || !f || f.open) return null;
  return f.open === false
    ? `${f.name} blocks port ${p.running}: other machines cannot reach the proxy until it is opened.`
    : `${f.name} may keep some or all other machines off port ${p.running}: remuda cannot tell for sure, since some rules need root to read or cover only some machines. This opens it on the LAN interface; rules or zones that name some machines may still need their own change:`;
}

export function pairingDetails(url: string, fingerprint: string): string {
  return `${url}#sha256=${fingerprint}`;
}

export function pairingTarget(value: string) {
  const [address, ...parts] = value.trim().split('#');
  let parsed: URL;
  try {
    parsed = new URL(address);
  } catch {
    return null;
  }
  if (parsed.username || parsed.password || address.includes('?') || !['/', '/v1', '/v1/'].includes(parsed.pathname))
    return null;
  const url = parsed.origin;
  const plaintext = parsed.protocol === 'http:';
  if (plaintext) {
    if (parts.length || !(parsed.hostname === '[::1]' || /^127(\.\d+){3}$/.test(parsed.hostname))) return null;
  } else if (parsed.protocol !== 'https:') return null;
  if (!parts.length) return { url, fingerprint: null, plaintext };
  const match = /^sha256=([a-f0-9]{64})$/i.exec(parts.join('#'));
  if (!match) return null;
  return { url, fingerprint: match[1].toLowerCase(), plaintext };
}
