import { createMemo, createSignal, For, Show } from 'solid-js';
import { api } from '../api';
import { createConfirm } from '../confirm';
import { copyText } from '../copy';
import { blocked, choices, cutsOff, mismatch, picked, status } from '../remote';
import { act, leave, load, store, toast } from '../state';
import type { Remote as Settings } from '../types';
import { Icon } from './Icon';

const copy = (text: string, what: string) =>
  copyText(text).then(
    () => toast(`${what} copied`),
    () => toast(`Could not copy the ${what.toLowerCase()}`, true),
  );

function Password(props: { r: Settings; done: () => void }) {
  const [current, setCurrent] = createSignal('');
  const [password, setPassword] = createSignal('');
  const [again, setAgain] = createSignal('');
  const save = async (ev: SubmitEvent) => {
    ev.preventDefault();
    const wrong = mismatch(password(), again(), props.r.shortest);
    if (wrong) return toast(wrong, true);
    try {
      const body = props.r.password ? { current: current(), password: password() } : { password: password() };
      toast((await api('/api/remote/password', body)).message);
      props.done();
    } catch (e) {
      toast((e as Error).message, true);
    }
    load();
  };
  const field = (label: string, autocomplete: string, value: () => string, set: (v: string) => void) => (
    <label>
      {label}
      <input
        type="password"
        required
        autocomplete={autocomplete}
        value={value()}
        onInput={(e) => set(e.currentTarget.value)}
      />
    </label>
  );
  return (
    <form class="password-form" onSubmit={save}>
      <input type="text" name="username" autocomplete="username" value="remuda" hidden />
      <Show when={props.r.password}>{field('Current password', 'current-password', current, setCurrent)}</Show>
      {field(`New password, ${props.r.shortest} characters or more`, 'new-password', password, setPassword)}
      {field('Confirm new password', 'new-password', again, setAgain)}
      <button class="btn go">{props.r.password ? 'Change' : 'Set'} password</button>
    </form>
  );
}

export function Remote() {
  const r = () => store.s!.remote;
  const [changing, setChanging] = createSignal(false);
  const [choosing, setChoosing] = createSignal(false);
  const direct = () => choosing() || r().listen.length > 0;
  const interfaces = createMemo(() => {
    const groups = new Map<string, string[]>();
    for (const { label, address } of choices(r())) {
      const group = groups.get(label);
      if (group) group.push(address);
      else groups.set(label, [address]);
    }
    return groups;
  });
  const [name, setName] = createSignal('');
  const confirm = createConfirm();
  const ready = () => r().password && r().names.length > 0;

  // Each change is made from the settings shown, so one waits for the last.
  let saving = false;
  const save = async (change: Partial<Settings>) => {
    if (saving) return false;
    const about = JSON.stringify(change);
    if (
      cutsOff(r(), change, location.host, location.protocol === 'https:') &&
      !confirm.ask('This can end your access from here. Click again to go on.', about)
    )
      return false;
    saving = true;
    return act('/api/remote', change).finally(() => (saving = false));
  };
  const addName = async (ev: SubmitEvent) => {
    ev.preventDefault();
    const n = name().trim();
    if (n && (await save({ names: [...r().names, n] }))) setName('');
  };

  return (
    <section class="proxy remote">
      <header class="proxy-head">
        <div>
          <h1>Remote access</h1>
          <p>
            Anyone with the password has full control of logins and proxy keys on this machine.
          </p>
        </div>
        <button
          class="switch"
          aria-label="Remote access"
          role="switch"
          aria-checked={r().enabled}
          disabled={!r().enabled && !ready()}
          title={r().enabled || ready() ? undefined : 'Set a password and add a host name first'}
          onClick={() => save({ enabled: !r().enabled })}
        >
          <i />
          {r().enabled ? 'On' : 'Off'}
        </button>
      </header>
      <div role="status" class={`proxy-status ${status(r()).tone}`}>{status(r()).text}</div>
      <Show when={confirm.text()}>
        <div class="proxy-status bad" role="alert">
          {confirm.text()}
        </div>
      </Show>

      <div class="access-grid">
        <section class="access-block">
          <h2>Sign-in and hosts</h2>
          <Show when={!ready()}>
            <p class="muted small">Remote access requires both a password and an allowed host name.</p>
          </Show>
          <div class="field-label">
            <span>{r().password ? 'Password set' : 'No password set'}</span>
            <button type="button" class="link" aria-expanded={changing()} onClick={() => setChanging(!changing())}>
              <Show when={!changing()} fallback="Cancel">{r().password ? 'Change' : 'Set'} password</Show>
            </button>
          </div>
          <Show when={r().password}>
            <p class="muted small">
              {r().sessions} {r().sessions === 1 ? 'browser is' : 'browsers are'} signed in. Changing the password signs every other browser out.
            </p>
          </Show>
          <Show when={changing()}>
            <Password r={r()} done={() => setChanging(false)} />
          </Show>

          <div class="field-label">Allowed host names</div>
          <div class="keys">
            <For each={r().names}>
              {(n) => (
                <div class="key-row">
                  <span class="key-name">{n}</span>
                  <button
                    class="btn danger"
                    aria-label={`Remove ${n}`}
                    disabled={r().enabled && r().names.length === 1}
                    onClick={() => save({ names: r().names.filter((x) => x !== n) })}
                  >
                    Remove
                  </button>
                </div>
              )}
            </For>
            <form class="inline" onSubmit={addName}>
              <input
                placeholder="e.g. box or box.tail1234.ts.net"
                aria-label="Host name"
                value={name()}
                onInput={(e) => setName(e.currentTarget.value)}
              />
              <button class="btn" disabled={!name().trim()}>
                Add name
              </button>
            </form>
          </div>
          <p class="muted small">Any other name is refused, which keeps other sites from reaching the page.</p>
        </section>
        <section class="access-block">
          <h2>How devices connect</h2>
          <p class="muted small">Remuda always listens on <code>127.0.0.1</code>. Choose how other devices reach the web console.</p>
          <div class="connection-options" role="group" aria-label="Connection method">
            <button
              aria-pressed={!direct()}
              onClick={async () => {
                if (!r().listen.length || await save({ listen: [] })) setChoosing(false);
              }}
            >
              <b>Through a reverse proxy</b>
              <span>Use Tailscale Serve or your own HTTPS proxy. Remuda listens only on this machine.</span>
            </button>
            <button aria-pressed={direct()} onClick={() => setChoosing(true)}>
              <b>Directly over HTTP</b>
              <span>Select the addresses where Remuda accepts connections when remote access is on.</span>
            </button>
          </div>
          <Show when={direct()}>
            <p class="http-warning">HTTP sends the password and page in plain text. Use an encrypted network such as Tailscale or put HTTPS in front.</p>
            <Show when={!r().listen.length}>
              <p class="muted small" role="status">Select an address to allow direct connections. Access through a reverse proxy is unchanged.</p>
            </Show>
            <div class="addresses">
              <For each={[...interfaces().keys()]}>
                {(label) => {
                  const addresses = () => interfaces().get(label) ?? [];
                  const selected = () => addresses().filter((ip) => r().listen.includes(ip)).length;
                  return (
                    <details open={selected() > 0 || addresses().length === 1}>
                      <summary>{label} <small>{selected()} of {addresses().length} selected</small></summary>
                      <For each={addresses()}>
                        {(address) => (
                          <label>
                            <input type="checkbox" checked={r().listen.includes(address)} onClick={(e) => {
                              e.preventDefault();
                              setChoosing(true);
                              save({ listen: picked(r(), address) });
                            }} />
                            <code>{address}</code>
                          </label>
                        )}
                      </For>
                    </details>
                  );
                }}
              </For>
            </div>
          </Show>
          <Show when={r().on && r().urls.length}>
            <div class="field-label">Open it at</div>
            <For each={r().urls}>
              {(u) => (
                <div class="field">
                  <code>{u.url}</code>
                  <span class="hint">{u.front ? 'through tailscale serve or another front end' : 'directly'}</span>
                  <button class="btn icon" title="Copy the address" onClick={() => copy(u.url, 'Address')}>
                    <Icon name="copy" />
                  </button>
                </div>
              )}
            </For>
          </Show>

          <For each={r().doors}>
            {(d) => (
              <Show when={blocked(d, r().port)}>
                {(why) => (
                  <div class="firewall">
                    <div class="proxy-status bad">
                      {d.address}: {why()}
                    </div>
                    <Show when={!d.error && d.firewall}>
                      {(f) => (
                        <div class="field env">
                          <pre>{f().commands.join('\n')}</pre>
                          <button
                            class="btn icon"
                            title="Copy the commands"
                            onClick={() => copy(f().commands.join('\n'), 'Commands')}
                          >
                            <Icon name="copy" />
                          </button>
                        </div>
                      )}
                    </Show>
                  </div>
                )}
              </Show>
            )}
          </For>
        </section>
      </div>

      <Show when={r().session}>
        <div class="inline">
          <button class="btn" onClick={leave}>
            Sign out of this browser
          </button>
        </div>
      </Show>
    </section>
  );
}
