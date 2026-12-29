import { describe, expect, it } from 'vitest';
import { baseUrl, blocked, exports, geminiNeedsHttps, keyLabel, masked, pairingDetails, pairingTarget, scopeAliases, status } from './proxy';
import type { Proxy } from './types';

const proxy = (over: Partial<Proxy> = {}): Proxy => ({
  enabled: false,
  port: 8317,
  lan: false,
  host: '127.0.0.1',
  firewall: null,
  running: null,
  error: null,
  baseUrls: { openai: 'http://127.0.0.1:8317/v1', claude: 'http://127.0.0.1:8317' },
  keys: [],
  routes: [],
  ...over,
});

describe('proxy', () => {
  it('shows one base URL per protocol', () => {
    expect(baseUrl(proxy(), 'openai')).toBe('http://127.0.0.1:8317/v1');
    expect(baseUrl(proxy(), 'claude')).toBe('http://127.0.0.1:8317');
  });

  it('writes the shell exports each protocol reads', () => {
    expect(exports(proxy(), 'claude', 'rmd-k')).toBe(
      'export ANTHROPIC_BASE_URL="http://127.0.0.1:8317"\nexport ANTHROPIC_API_KEY="rmd-k"',
    );
    expect(exports(proxy(), 'openai', 'rmd-k')).toBe(
      'export OPENAI_BASE_URL="http://127.0.0.1:8317/v1"\nexport OPENAI_API_KEY="rmd-k"',
    );
  });

  it('uses the root for Gemini CLI and warns about remote cleartext URLs', () => {
    expect(exports(proxy(), 'gemini', 'rmd-test')).toBe(
      'export GOOGLE_GEMINI_BASE_URL="http://127.0.0.1:8317"\nexport GEMINI_API_KEY="rmd-test"',
    );
    expect(geminiNeedsHttps(proxy())).toBe(false);
    for (const root of ['http://192.0.2.1:8317', 'https://proxy.example']) {
      const p = proxy({ baseUrls: { openai: root + '/v1', claude: root } });
      expect(baseUrl(p, 'gemini')).toBe(root);
      expect(geminiNeedsHttps(p)).toBe(root.startsWith('http:'));
    }
  });

  it('masks a key without giving its length away exactly', () => {
    expect(masked('abc')).toHaveLength(8);
    expect(masked('x'.repeat(48))).toHaveLength(24);
  });

  it('says whether it listens', () => {
    expect(status(proxy())).toEqual({ text: 'Off', tone: 'muted' });
    expect(status(proxy({ enabled: true, running: 8317 })).tone).toBe('good');
    expect(status(proxy({ enabled: true, error: 'cannot listen' }))).toEqual({ text: 'cannot listen', tone: 'bad' });
  });

  it('names the address other machines use, without claiming they reach it', () => {
    expect(status(proxy({ enabled: true, running: 8317, lan: true, host: '192.168.1.5' }))).toEqual({
      text: 'Listening on every interface, port 8317; other machines use 192.168.1.5',
      tone: 'good',
    });
    const lost = status(proxy({ enabled: true, running: 8317, lan: true, host: null }));
    expect(lost.tone).toBe('bad');
    expect(lost.text).toContain('LAN address was not found');
  });

  it('shows the advertised HTTPS origin even without a LAN address', () => {
    const publicUrl = 'https://proxy.example';
    const p = proxy({
      enabled: true,
      running: 8317,
      lan: true,
      host: null,
      publicUrl,
      baseUrls: { openai: publicUrl + '/v1', claude: publicUrl },
    });
    expect(status(p).text).toContain(publicUrl);
    expect(exports(p, 'openai', 'rmd-k')).toContain('OPENAI_BASE_URL="https://proxy.example/v1"');
    expect(exports(p, 'claude', 'rmd-k')).toContain('ANTHROPIC_BASE_URL="https://proxy.example"');
  });

  it('warns only when a firewall may block the lan port', () => {
    const ufw = (open: boolean | null) => ({ name: 'ufw', open, commands: ['sudo ufw allow 8317/tcp'] });
    const on = { enabled: true, running: 8317, lan: true };
    expect(blocked(proxy({ ...on, firewall: ufw(false) }))).toContain('ufw blocks port 8317');
    expect(blocked(proxy({ ...on, firewall: ufw(null) }))).toContain('cannot tell for sure');
    expect(blocked(proxy({ ...on, firewall: ufw(true) }))).toBeNull();
    expect(blocked(proxy({ ...on, firewall: null }))).toBeNull();
    expect(blocked(proxy({ ...on, lan: false, firewall: ufw(false) }))).toBeNull();
    expect(blocked(proxy({ ...on, running: null, firewall: ufw(false) }))).toBeNull();
  });
});

describe('scoped key labels', () => {
  const key = (scope?: { alias?: string; aliases?: string[]; fallback?: string; policy: string }) => ({
    id: 'k',
    name: 'ci',
    key: 'rmd-scoped-x',
    created: 0,
    scope,
  });

  it('reads a single alias in either spelling', () => {
    expect(scopeAliases({ alias: 'ocr', policy: 'work' })).toEqual(['ocr']);
    expect(scopeAliases({ aliases: ['ocr'], policy: 'work' })).toEqual(['ocr']);
  });

  it('lists every alias and the fallback', () => {
    expect(keyLabel(key())).toBe('ci · unrestricted');
    expect(keyLabel(key({ alias: 'ocr', policy: 'work' }))).toBe('ci · ocr / work');
    expect(keyLabel(key({ aliases: ['claude-opus-5-5', 'ocr'], fallback: 'claude-opus-5-5', policy: 'work' }))).toBe(
      'ci · claude-opus-5-5, ocr, others to claude-opus-5-5 / work',
    );
  });
});

describe('proxy pairing', () => {
  const url = 'https://[::1]:8317';
  const fingerprint = 'ab'.repeat(32);

  it('round-trips an origin and a full fingerprint without a key', () => {
    expect(pairingTarget(pairingDetails(url, fingerprint.toUpperCase()))).toEqual({ url, fingerprint, plaintext: false });
    expect(pairingTarget(url)).toEqual({ url, fingerprint: null, plaintext: false });
  });

  it('flags plaintext only on numeric loopback and rejects non-local HTTP', () => {
    for (const url of ['http://127.0.0.1:8317', 'http://127.1.2.3', 'http://[::1]:8317']) {
      expect(pairingTarget(url)).toEqual({ url, fingerprint: null, plaintext: true });
    }
    for (const invalid of ['http://localhost', 'http://127.0.0.1.example', 'http://box.example', 'ftp://[::1]',
      'not a URL', 'https://user@box.example', 'https://box.example/path', 'https://box.example?query']) {
      expect(pairingTarget(invalid)).toBeNull();
    }
    expect(pairingTarget('HTTPS://BOX.example:8317/v1')).toEqual({
      url: 'https://box.example:8317', fingerprint: null, plaintext: false,
    });
  });

  it('never treats malformed pairing details as ordinary trust', () => {
    for (const fragment of ['', 'sha256=abc', 'sha256=' + fingerprint + '#', 'sha256=' + 'x'.repeat(64)]) {
      expect(pairingTarget(url + '#' + fragment)).toBeNull();
    }
    expect(pairingTarget(pairingDetails('http://127.0.0.1', fingerprint))).toBeNull();
  });
});
