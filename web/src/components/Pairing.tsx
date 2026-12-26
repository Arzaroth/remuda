import { createSignal, Show } from 'solid-js';
import { createConfirm } from '../confirm';
import { copyText } from '../copy';
import { pairingDetails, pairingTarget } from '../proxy';
import { act, toast } from '../state';
import type { Proxy, Watched } from '../types';

export function Certificate(props: { proxy: Proxy }) {
  const p = () => props.proxy;
  const cert = () => p().certificate!;
  const [url, setUrl] = createSignal<string>();
  const address = () => url() ?? cert().suggested ?? '';
  const [busy, setBusy] = createSignal(false);
  const confirm = createConfirm();

  const change = async (action: 'generate' | 'off') => {
    if (busy()) return;
    const registration = cert().registration;
    const replace = !!p().https;
    const target = address().trim();
    const warning = action === 'off'
      ? 'Bind Remuda to loopback and clear HTTPS? External reverse proxies can still forward requests.'
      : replace ? 'Replace the certificate? Paired desktops will need to pair again.'
        : 'Replace the advertised proxy URL and enable built-in HTTPS?';
    if ((action === 'off' || replace || p().publicUrl) &&
      !confirm.ask(warning, JSON.stringify([registration, action, target]))) return;
    setBusy(true);
    try {
      if (await act('/api/proxy/https', { action, registration, replace, url: target })) setUrl(undefined);
    } finally {
      setBusy(false);
    }
  };

  const copy = async () => {
    try {
      await copyText(cert().selfIssued ? pairingDetails(p().baseUrls.claude, cert().fingerprint!) : p().baseUrls.claude);
      toast(cert().selfIssued ? 'Proxy URL and fingerprint copied. Enter the key separately.' : 'Proxy URL copied');
    } catch {
      toast('Could not copy pairing details', true);
    }
  };

  return (
    <details class="pairing">
      <summary>Proxy HTTPS {p().https ? '· On' : '· Set up'}</summary>
      <Show when={p().https}>
        <Show when={cert().fingerprint && cert().expires} fallback={<p role="alert">Check the certificate and key in Status.</p>}>
          <div class="pairing-info">
            <b>{p().baseUrls.claude}</b>
            <span>SHA-256 · Expires {new Date(cert().expires!).toLocaleDateString()}</span>
            <code>{cert().fingerprint}</code>
            <button type="button" class="btn" onClick={copy}>{cert().selfIssued ? 'Copy pairing details' : 'Copy proxy URL'}</button>
          </div>
          <p>Paste into Status on your desktop through a trusted channel. Copy the access key separately.</p>
          <Show when={!p().enabled || !p().lan}>
            <p>For a direct connection, turn on the API proxy and Reachable from other machines.</p>
          </Show>
        </Show>
      </Show>
      <form class="pairing-form" onSubmit={(event) => { event.preventDefault(); void change('generate'); }}>
        <Show when={cert().pendingLan}>
          {(origin) => <p role="alert">Setup was interrupted. Retrying {origin()} restores LAN access over HTTPS. Clear HTTPS to cancel.</p>}
        </Show>
        <label>Server URL
          <input required type="url" pattern="https://.+" placeholder={`https://server.example:${p().port}`}
            value={address()} onInput={(event) => { confirm.disarm(); setUrl(event.currentTarget.value); }} />
        </label>
        <p>Use a name or IP your desktop can reach, including the proxy port. A self-signed certificate lasts one year.
          Other clients such as Claude Code need separate certificate trust.</p>
        <div class="inline">
          <button class="btn go" disabled={busy()}>{p().https ? 'Replace with self-signed certificate' : 'Create self-signed certificate'}</button>
          <Show when={p().https || p().publicUrl || cert().pendingLan}>
            <button type="button" class="btn" disabled={busy()} onClick={() => change('off')}>Clear HTTPS</button>
          </Show>
        </div>
        <Show when={confirm.text()}><p role="alert">{confirm.text()} Click again to confirm.</p></Show>
      </form>
    </details>
  );
}

export function AddWatch(props: { disabled: boolean }) {
  const [address, setAddress] = createSignal('');
  const [busy, setBusy] = createSignal(false);
  const target = () => pairingTarget(address());
  let details!: HTMLDetailsElement;
  let key!: HTMLInputElement;
  let name!: HTMLInputElement;
  const add = async (event: SubmitEvent) => {
    event.preventDefault();
    const pairing = target();
    if (!pairing || busy() || props.disabled) return;
    const { url, fingerprint } = pairing;
    setBusy(true);
    try {
      if (await act('/api/watch/add', { url, fingerprint, name: name.value.trim(), key: key.value.trim() })) {
        setAddress('');
        name.value = '';
        details.open = false;
      }
    } finally {
      key.value = '';
      setBusy(false);
    }
  };
  return (
    <details class="pairing" ref={details} onToggle={() => { if (!details.open) key.value = ''; }}>
      <summary>Watch another machine</summary>
      <form class="pairing-form" onSubmit={add} autocomplete="off">
        <p>Copy pairing details from the server’s API proxy card over a trusted connection.
          For a publicly trusted certificate, paste the HTTPS URL alone.</p>
        <label>Pairing details or proxy URL
          <input required spellcheck={false} value={address()} disabled={busy()}
            onInput={(event) => setAddress(event.currentTarget.value)} placeholder="https://server.example:8317" />
        </label>
        <Show when={address().trim()}>
          <Show when={target()} fallback={<span role="alert">Use an HTTPS proxy URL, complete pairing details, or a numeric loopback URL.</span>}>
            {(pair) => (
              <div class="pairing-info">
                <b>{pair().url}</b>
                <Show when={!pair().plaintext} fallback={
                  <span role="alert">Plain HTTP on loopback. Remuda sends the key without TLS or certificate verification. Check your tunnel before continuing.</span>
                }>
                  <Show when={pair().fingerprint} fallback={<span>Use standard certificate trust for HTTPS</span>}>
                    {(pin) => <span>Verify this SHA-256 fingerprint with the server <code>{pin()}</code></span>}
                  </Show>
                </Show>
              </div>
            )}
          </Show>
        </Show>
        <label>Proxy key<input ref={key} type="password" required autocomplete="off" disabled={busy()} placeholder="rmd-…" /></label>
        <label>Machine name (optional)<input ref={name} disabled={busy()} placeholder="Defaults to the host" /></label>
        <div class="inline">
          <button class="btn go" disabled={props.disabled || busy() || !target()?.url}>{busy() ? 'Checking…' : 'Check and watch'}</button>
        </div>
      </form>
    </details>
  );
}

export function RemoveWatch(props: { machine: Watched; disabled: boolean }) {
  const confirm = createConfirm();
  const [busy, setBusy] = createSignal(false);
  const remove = async () => {
    const { name, registration } = props.machine;
    if (!confirm.ask(`Stop watching ${name} and forget its key?`, registration)) return;
    setBusy(true);
    try {
      await act('/api/watch/remove', { name, registration });
    } finally {
      setBusy(false);
    }
  };
  return (
    <div>
      <button class="linkish" disabled={props.disabled || busy()} onClick={remove}>Stop watching</button>
      <Show when={confirm.text()}> {confirm.text()} Click again to confirm.</Show>
    </div>
  );
}
