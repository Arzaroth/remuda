import { createEffect, createSignal, For, on, onCleanup, onMount, Show } from 'solid-js';
import { api } from '../api';
import { createConfirm } from '../confirm';
import { copyText } from '../copy';
import { load, store, toast } from '../state';
import { closeSheet } from '../sheet';
import { answers, heading, opening, seeded, type Field } from '../signin';
import { overwrite, taken } from '../windows';
import { ProviderIcon } from './ProviderIcon';

type Login = {
  id: string;
  url: string;
  needsCode: boolean;
  asksFor: string;
  fields: Field[];
  localOnly: boolean;
  machine: string | null;
  userCode: string | null;
  opensIn: string | null;
  name: string;
};
type Window = 'private' | 'profile' | 'normal';
const ends: Record<string, string> = {
  claude: 'with a code to paste back here',
  codex: 'with a device code to type in',
};
const anywhere: Record<string, string> = {
  claude: 'Paste the code instead',
  codex: 'Type a device code instead',
};
type Settings = {
  browsers: { id: string; name: string }[];
  browser: string | null;
  window: Window;
  paste: boolean;
  opensIn: string | null;
  remote: boolean;
};
const windows: [Window, string][] = [
  ['private', 'Private window'],
  ['profile', "The login's own profile"],
  ['normal', 'Normal window'],
];

const remudas = (l: Login) => (l.machine ? `${l.machine}, the machine remuda runs on` : 'the machine remuda runs on');

export function AddAccount(props: { provider?: string; again?: string }) {
  const [provider, setProvider] = createSignal(props.provider ?? store.s!.providers[0]?.id ?? '');
  createEffect(on(() => props.provider, (p) => p && setProvider(p), { defer: true }));
  const [name, setName] = createSignal(props.again ?? '');
  const again = () =>
    props.again ? store.s!.credentials.find((c) => c.provider === provider() && c.name === props.again) : undefined;
  const [login, setLogin] = createSignal<Login | null>(null);
  const [code, setCode] = createSignal('');
  const [typed, setTyped] = createSignal<Record<string, string>>({});
  const confirm = createConfirm();
  const [settings, setSettings] = createSignal<Settings | null>(null);
  onMount(() => {
    api<Settings>('/api/login/settings').then(setSettings, () => {});
  });
  const choose = async (change: Partial<Pick<Settings, 'browser' | 'window' | 'paste'>>) => {
    const now = settings();
    if (!now) return;
    try {
      const next = await api<Settings>('/api/login/settings', {
        browser: change.browser !== undefined ? change.browser : now.browser,
        window: change.window ?? now.window,
        paste: change.paste ?? now.paste,
      });
      setSettings(next);
      const l = login();
      if (l) setLogin({ ...l, opensIn: next.opensIn });
    } catch (e) {
      toast((e as Error).message, true);
    }
  };
  let openLogin: string | null = null;
  const [beginning, setBeginning] = createSignal(false);
  let codeInput: HTMLInputElement | undefined;
  let picker: HTMLDivElement | undefined;
  onCleanup(() => {
    if (openLogin) api('/api/login/cancel', { id: openLogin }).catch(() => {});
    openLogin = null;
  });
  const step = (ev: KeyboardEvent) => {
    const ids = store.s!.providers.map((p) => p.id);
    const at = ids.indexOf(provider());
    const by = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[ev.key];
    if (!by || at < 0) return;
    ev.preventDefault();
    setProvider(ids[(at + by + ids.length) % ids.length]);
    picker?.querySelector<HTMLButtonElement>('[aria-checked="true"]')?.focus();
  };

  const done = async (l: Login, code?: string) => {
    try {
      const r = await api('/api/login/finish', { id: l.id, code, fields: answers(l.fields, typed()) });
      toast(r.message);
      if (openLogin === l.id) {
        setLogin(null);
        setName(props.again ?? '');
        if (props.again) closeSheet();
      }
    } catch (e) {
      if (openLogin === l.id) toast((e as Error).message, true);
    }
    if (openLogin === l.id) openLogin = null;
    load();
  };

  const cancel = async (l: Login) => {
    openLogin = null;
    setLogin(null);
    await api('/api/login/cancel', { id: l.id }).catch(() => {});
  };

  const submit = async (ev: SubmitEvent) => {
    ev.preventDefault();
    const p = provider();
    const n = name().trim();
    const creds = store.s!.credentials;
    const replacingKey = props.again && !store.s!.providers.find((item) => item.id === p)?.signsOut;
    const force = (!props.again || replacingKey) && taken(creds, p, n);
    if (force && !confirm.ask(overwrite(creds, p, n), `${p}/${n}`)) return;
    confirm.disarm();
    if (beginning()) return;
    setBeginning(true);
    let begun: Login;
    try {
      if (openLogin) await api('/api/login/cancel', { id: openLogin }).catch(() => {});
      // Its callback would reach the machine remuda runs on, not this browser.
      const paste = settings()?.remote || settings()?.paste;
      begun = { ...(await api('/api/login', { provider: p, name: n, force, paste, again: !!props.again })), name: n };
    } catch (e) {
      return toast((e as Error).message, true);
    } finally {
      setBeginning(false);
    }
    openLogin = begun.id;
    setCode('');
    setTyped(seeded(begun.fields, again()));
    setLogin(begun);
    if (begun.needsCode) codeInput?.focus();
    else done(begun);
  };

  const open = async (l: Login) => {
    const how = opening(l.opensIn, settings()?.window);
    if (how.by === 'hand') return;
    if (how.by === 'remuda') {
      try {
        const r = await api<{ opened: boolean }>('/api/login/open', { id: l.id });
        if (r.opened) return toast(`Opened it in ${how.place}`);
      } catch (e) {
        return toast((e as Error).message, true);
      }
      if (opening(null, settings()?.window).by === 'hand') {
        return toast(`Could not open ${how.place}; open the link above in a private window`, true);
      }
      toast(`Could not open ${how.place}; use the link above if no tab opens`, true);
    }
    window.open(l.url, '_blank', 'noopener');
  };

  const copy = (url: string) =>
    copyText(url).then(
      () => toast('Sign-in link copied'),
      () => toast('Could not copy the link', true),
    );

  return (
    <section class="add">
      <Show
        when={props.again}
        fallback={
          <>
            <h2 id="add-title">Add a login</h2>
            <p>
              Choose a CLI and give the login a name. You’ll sign in through your browser.
            </p>
          </>
        }
      >
        <h2 id="add-title">Sign in to {props.again}</h2>
        <p>
          Sign in with {again()?.email || 'its account'} in your browser. remuda replaces the tokens of{' '}
          {`${provider()}/${props.again}`} and keeps its settings. If the CLI uses this login, remuda updates it too.
        </p>
      </Show>
      <form onSubmit={submit} classList={{ again: !!props.again }}>
        <Show when={!props.again}>
          <div class="pick-cli" role="radiogroup" aria-label="CLI" ref={picker} onKeyDown={step}>
            <For each={store.s!.providers}>
              {(p) => (
                <button
                  type="button"
                  role="radio"
                  aria-checked={provider() === p.id}
                  tabIndex={provider() === p.id ? 0 : -1}
                  onClick={() => setProvider(p.id)}
                >
                  <ProviderIcon provider={p.id} size={22} />
                  {p.name}
                </button>
              )}
            </For>
          </div>
          <label class="login-name">
            Login name
            <input
              placeholder="e.g. work"
              required
              pattern="[A-Za-z0-9_][A-Za-z0-9._\-]*"
              aria-label="Name"
              value={name()}
              onInput={(e) => setName(e.currentTarget.value)}
            />
          </label>
        </Show>
        <button class="btn go" disabled={beginning()} data-armed={confirm.text() ? '1' : undefined} type="submit">
          {beginning() ? 'Starting sign-in…' : confirm.text() ?? 'Sign in'}
        </button>
      </form>
      <Show when={settings()?.opensIn}>
        <div class="opens-in">
          <span class="aside">Sign-ins open in</span>
          <select
            aria-label="Browser"
            value={settings()!.browser ?? ''}
            onChange={(e) => choose({ browser: e.currentTarget.value || null })}
          >
            <option value="">The default browser</option>
            <For each={settings()!.browsers}>{(b) => <option value={b.id}>{b.name}</option>}</For>
          </select>
          <select
            aria-label="Window"
            value={settings()!.window}
            onChange={(e) => choose({ window: e.currentTarget.value as Window })}
          >
            <For each={windows}>{([id, label]) => <option value={id}>{label}</option>}</For>
          </select>
        </div>
      </Show>
      <Show when={settings()?.remote && ends[provider()]}>
        {(how) => <div class="opens-in aside">You opened this page from another machine, so this sign-in ends {how()}.</div>}
      </Show>
      <Show when={settings() && !settings()!.remote && anywhere[provider()]}>
        <label class="opens-in">
          <input
            type="checkbox"
            checked={settings()!.paste}
            onChange={(e) => choose({ paste: e.currentTarget.checked })}
          />
          <span class="aside">{anywhere[provider()]}, to sign in from a browser on another machine than remuda's</span>
        </label>
      </Show>
      <Show when={login()}>
        {(l) => {
          return (
            <div class="signin">
              <h3>Finish in your browser</h3>
              <div>
                Sign in with the account to store as <b>{l().name}</b>,{' '}
                {l().localOnly ? `in a browser on ${remudas(l())}, since it calls back there` : 'in any browser'}:
              </div>
              <Show when={settings()?.remote && l().localOnly}>
                <div class="aside">This sign-in cannot be finished from here: it calls back to that machine.</div>
              </Show>
              <a class="signin-link" href={l().url} target="_blank" rel="noopener">
                {l().url}
              </a>
              <Show when={l().userCode}>
                {(c) => (
                  <div>
                    Enter the code <b class="user-code">{c()}</b> there.
                  </div>
                )}
              </Show>
              <div class="inline">
                <Show when={opening(l().opensIn, settings()?.window).by !== 'hand'}>
                  <button type="button" class="btn go" onClick={() => open(l())}>
                    {l().opensIn ? `Open in ${l().opensIn}` : 'Open in a new tab'}
                  </button>
                </Show>
                <button type="button" class="btn" onClick={() => copy(l().url)}>
                  Copy the link
                </button>
              </div>
              <Show when={opening(l().opensIn, settings()?.window).by === 'hand'}>
                <div class="aside">
                  {settings()?.remote ? 'Open' : 'remuda cannot open a window where it runs: open'} the link in a private
                  window, so this browser's own session stays as it is.
                </div>
              </Show>
              <Show
                when={l().needsCode}
                fallback={
                  <div class="inline">
                    <span class="aside" role="status">Waiting for the browser to finish signing in&hellip;</span>
                    <button class="btn" onClick={() => cancel(l())}>
                      Cancel
                    </button>
                  </div>
                }
              >
                <For each={l().fields}>
                  {(f) => (
                    <label class="inline">
                      <span class="aside">{heading(f)}</span>
                      <Show
                        when={f.choices.length}
                        fallback={
                          <input
                            type="password"
                            autocomplete="off"
                            placeholder={`Paste ${f.label}, or leave it empty`}
                            value={typed()[f.name] ?? ''}
                            onInput={(e) => setTyped({ ...typed(), [f.name]: e.currentTarget.value })}
                          />
                        }
                      >
                        <select
                          value={typed()[f.name] ?? f.choices[0]}
                          onChange={(e) => setTyped({ ...typed(), [f.name]: e.currentTarget.value })}
                        >
                          <For each={f.choices}>{(c) => <option value={c}>{c}</option>}</For>
                        </select>
                      </Show>
                    </label>
                  )}
                </For>
                <div class="inline">
                  <input
                    ref={codeInput}
                    placeholder={`Paste ${l().asksFor}`}
                    value={code()}
                    onInput={(e) => setCode(e.currentTarget.value)}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter' && !e.isComposing) {
                        e.preventDefault();
                        done(l(), code());
                      }
                    }}
                  />
                  <button class="btn go" onClick={() => done(l(), code())}>
                    Finish sign-in
                  </button>
                  <button class="btn" onClick={() => cancel(l())}>
                    Cancel
                  </button>
                </div>
              </Show>
            </div>
          );
        }}
      </Show>
    </section>
  );
}
