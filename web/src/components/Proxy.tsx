import { createSignal, For, Show } from 'solid-js';
import { Certificate } from './Pairing';
import { ProviderIcon } from './ProviderIcon';
import { createConfirm } from '../confirm';
import { copyText } from '../copy';
import { api } from '../api';
import { load, store, toast } from '../state';
import { remember, remembered } from '../storage';
import { baseUrl, blocked, exports, geminiNeedsHttps, masked, keyLabel, picked, setPicked, PROTOCOLS, status, type Protocol } from '../proxy';
import { Icon } from './Icon';

async function send(path: string, body: unknown): Promise<boolean> {
  try {
    const r = await api(path, body);
    if (path === '/api/proxy/keys') setPicked(r.id);
    if (r.message) toast(r.message);
    return true;
  } catch (e) {
    toast((e as Error).message, true);
    return false;
  } finally {
    await load();
  }
}

const copy = (text: string, what: string) =>
  copyText(text).then(
    () => toast(`${what} copied`),
    () => toast(`Could not copy the ${what.toLowerCase()}`, true),
  );

export function Proxy() {
  const p = () => store.s!.proxy;
  const [protocol, setProtocol] = createSignal<Protocol>(remembered<Protocol>('remuda-proxy-protocol') || 'openai');
  const [shown, setShown] = createSignal(false);
  const [managing, setManaging] = createSignal(false);
  if (picked() === null && p().keys.length === 1) setPicked(p().keys[0].id);
  const [name, setName] = createSignal('');
  const [port, setPort] = createSignal('');
  const [armed, setArmed] = createSignal<string | null>(null);
  const [switching, setSwitching] = createSignal(false);
  const confirm = createConfirm();

  const pick = (id: Protocol) => {
    setProtocol(id);
    remember('remuda-proxy-protocol', id);
  };
  const key = () => p().keys.find((k) => k.id === picked());
  const format = () => PROTOCOLS.find((x) => x.id === protocol())!.format;

  const addKey = async (ev: SubmitEvent) => {
    ev.preventDefault();
    const n = name().trim();
    if (!n) return;
    setShown(false);
    if (await send('/api/proxy/keys', { name: n })) setName('');
  };
  const removeKey = (id: string, n: string) => {
    if (!confirm.ask(`Remove the key ${n}? Clients using it stop working.`, id)) return setArmed(id);
    send('/api/proxy/keys/remove', { id });
  };
  const savePort = (ev: SubmitEvent) => {
    ev.preventDefault();
    const n = Number(port());
    if (!Number.isInteger(n) || n < 1 || n > 65535) return toast('A port is a number from 1 to 65535', true);
    send('/api/proxy/settings', { port: n }).then((ok) => ok && setPort(''));
  };

  return (
    <section class="proxy">
      <header class="proxy-head">
        <div>
          <h1>API proxy</h1>
          <p>
            Unrestricted keys use the provider’s global login unless the local <a href="#/mesh">proxy mesh</a> forwards the request. Use <a href="#/routing">Routing</a> to limit a key to specific aliases and accounts.
          </p>
        </div>
        <button
          class="switch"
          aria-label="API proxy"
          role="switch"
          aria-checked={p().enabled}
          onClick={() => send('/api/proxy/settings', { enabled: !p().enabled })}
        >
          <i />
          {p().enabled ? 'On' : 'Off'}
        </button>
      </header>
      <div role="status" class={`proxy-status ${status(p()).tone}`}>{status(p()).text}</div>

      <div class="access-grid">
        <section class="access-block">
          <h2>Network</h2>
          <Show when={p().certificate}><Certificate proxy={p()} /></Show>
          <div class="proxy-lan">
            <div>
              <div class="lan-title">Reachable from other machines</div>
              <p class="muted">
                Listens on every interface.{' '}
                {p().https
                  ? 'Other machines must use HTTPS. Local clients can still use HTTP.'
                  : 'Keys and requests travel over plain HTTP. Set up HTTPS on the server before enabling remote access.'}
              </p>
            </div>
            <button
              class="switch"
              role="switch"
              aria-label="Reachable from other machines"
              aria-checked={p().lan}
              disabled={switching()}
              onClick={() => {
                setSwitching(true);
                send('/api/proxy/settings', { lan: !p().lan }).finally(() => setSwitching(false));
              }}
            >
              <i />
              {p().lan ? 'On' : 'Off'}
            </button>
          </div>
          <Show when={blocked(p())}>
            {(text) => (
              <div class="firewall">
                <div class="proxy-status bad">{text()}</div>
                <div class="field env">
                  <pre>{p().firewall!.commands.join('\n')}</pre>
                  <button
                    class="btn icon"
                    title="Copy the commands"
                    onClick={() => copy(p().firewall!.commands.join('\n'), 'Commands')}
                  >
                    <Icon name="copy" />
                  </button>
                </div>
              </div>
            )}
          </Show>

          <Show when={p().routes.length}>
            <div class="field-label">Models it routes</div>
            <ul class="routes">
              <For each={p().routes}>
                {(r) => (
                  <li>
                    <ProviderIcon provider={r.provider} size={16} />
                    <code>{r.models.join(', ')}</code>
                    <span class="muted">speaks {r.formats.join(' · ')}</span>
                  </li>
                )}
              </For>
            </ul>
            <p class="muted small">
              Any model with the same prefix routes the same way; <code>provider/model</code> names a provider outright.
            </p>
          </Show>
        </section>
        <section class="access-block">
          <h2>Client setup</h2>
          <div class="field-label">Client protocol</div>
          <div class="segmented protocols" role="group" aria-label="Protocol">
            <For each={PROTOCOLS}>
              {(x) => (
                <button aria-pressed={protocol() === x.id} onClick={() => pick(x.id)}>
                  <Show when={x.id === 'gemini'} fallback={<ProviderIcon provider={x.id === 'claude' ? 'claude' : 'codex'} size={18} />}>
                    <svg width="18" height="18" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                      <path d="M12 0C11 7 7 11 0 12c7 1 11 5 12 12 1-7 5-11 12-12C17 11 13 7 12 0Z" />
                    </svg>
                  </Show>
                  {x.name}
                </button>
              )}
            </For>
          </div>

          <div class="field-label">
            <span>API base URL</span>
            <span class="hint">{format()}</span>
          </div>
          <div class="field">
            <code>{baseUrl(p(), protocol())}</code>
            <button class="btn icon" title="Copy the base URL" onClick={() => copy(baseUrl(p(), protocol()), 'Base URL')}>
              <Icon name="copy" />
            </button>
          </div>

          <Show when={protocol() === 'gemini'}>
            <p class="hint">
              Use API key mode and choose a model or alias served by this proxy. Check for an existing <code>GOOGLE_API_KEY</code> that could override the proxy key.
              <Show when={geminiNeedsHttps(p())}>{' '}Gemini CLI requires HTTPS on the LAN. Use the local loopback address on this machine or configure HTTPS.</Show>
            </p>
          </Show>

          <div class="field-label">
            <span>Access key</span>
            <button class="link" aria-expanded={managing()} onClick={() => setManaging(!managing())}>
              {managing() ? 'Done' : 'Manage keys'}
            </button>
          </div>
          <Show when={p().keys.length} fallback={<div class="field empty">Create an access key under Manage keys.</div>}>
            <div class="field">
              <select
                aria-label="Key"
                value={key()?.id ?? ''}
                onChange={(e) => {
                  setShown(false);
                  setPicked(e.currentTarget.value);
                }}
              >
                <option value="" selected={!key()}>Choose key</option>
                <For each={p().keys}>
                  {(x) => <option value={x.id} selected={x.id === picked()}>{keyLabel(x)}</option>}
                </For>
              </select>
            </div>
          </Show>
          <Show when={key()}>
            {(k) => (
              <div class="field">
                <code>{shown() ? k().key : masked(k().key)}</code>
                <button
                  class="btn icon"
                  aria-pressed={shown()}
                  title={shown() ? 'Hide the key' : 'Show the key'}
                  onClick={() => setShown(!shown())}
                >
                  <Icon name="show" />
                </button>
                <button class="btn icon" title="Copy the key" onClick={() => copy(k().key, 'Key')}>
                  <Icon name="copy" />
                </button>
              </div>
            )}
          </Show>

          <Show when={key()}>
            {(k) => (
              <>
                <div class="proxy-lan">
                  <div>
                    <div class="lan-title">Remote sign-in with {k().name}</div>
                    <p class="muted">Allow this key to renew existing logins for the same account within its permissions.</p>
                  </div>
                  <button
                    class="switch"
                    role="switch"
                    aria-label={`Remote sign-in with ${k().name}`}
                    aria-checked={!!k().relogin}
                    onClick={() => send('/api/proxy/keys/relogin', { id: k().id, allow: !k().relogin })}
                  >
                    <i />
                    {k().relogin ? 'On' : 'Off'}
                  </button>
                </div>
                <div class="field-label">
                  <span>Shell · {keyLabel(k())}</span>
                  <span class="hint">paste before running the client</span>
                </div>
                <div class="field env">
                  <pre>{exports(p(), protocol(), shown() ? k().key : masked(k().key))}</pre>
                  <button
                    class="btn icon"
                    title="Copy the exports"
                    onClick={() => copy(exports(p(), protocol(), k().key), 'Exports')}
                  >
                    <Icon name="copy" />
                  </button>
                </div>
              </>
            )}
          </Show>

          <Show when={managing()}>
            <div class="keys">
              <For each={p().keys}>
                {(k) => (
                  <div class="key-row">
                    <span class="key-name">{keyLabel(k)}</span>
                    <span class="muted">made {new Date(k.created).toLocaleDateString()}</span>
                    <button class="btn danger" onClick={() => removeKey(k.id, k.name)}>
                      {confirm.text() !== null && armed() === k.id ? 'Click again' : 'Remove'}
                    </button>
                  </div>
                )}
              </For>
              <Show when={confirm.text()}>
                <div class="muted">{confirm.text()}</div>
              </Show>
              <form class="inline" onSubmit={addKey}>
                <input placeholder="Key name, e.g. laptop" value={name()} onInput={(e) => setName(e.currentTarget.value)} />
                <button class="btn go" disabled={!name().trim()}>
                  Make unrestricted key
                </button>
              </form>
              <form class="inline" onSubmit={savePort}>
                <input
                  inputmode="numeric"
                  placeholder={`Port, now ${p().port}`}
                  value={port()}
                  onInput={(e) => setPort(e.currentTarget.value)}
                />
                <button class="btn" disabled={!port().trim()}>
                  Change port
                </button>
              </form>
            </div>
          </Show>
        </section>
      </div>
    </section>
  );
}
