import { createMemo, createSignal, For, Show } from 'solid-js';
import { AddWatch, RemoveWatch } from './Pairing';
import { ago, date, plural } from '../format';
import { act, load, now, toast } from '../state';
import { api } from '../api';
import type { Level, State, Vital, Watched } from '../types';
import { detail, parts, tone, worst } from '../vitals';

export function healthTone(s: State): '' | 'warn' | 'bad' {
  return tone(worst(s.health.vitals));
}

function Text(props: { text: string }) {
  return (
    <For each={parts(props.text)}>
      {(p) =>
        p.kind === 'code' ? (
          <code>{p.text}</code>
        ) : p.kind === 'link' ? (
          <a href={p.text} target="_blank" rel="noopener noreferrer">
            {p.text}
          </a>
        ) : (
          p.text
        )
      }
    </For>
  );
}

const levels = { ok: 'Passed', info: 'Info', warn: 'Warning', bad: 'Error' };

function Row(props: { v: Vital }) {
  const [open, setOpen] = createSignal(false);
  const items = () => props.v.items ?? [];
  const id = () => `vital-${props.v.id}`;
  return (
    <div class="vital">
      <span class={`check-state ${props.v.level}`}>{levels[props.v.level]}</span>
      <div class="vital-body">
        <div>
          <b>{props.v.title}</b> <Text text={detail(props.v, now())} />
          <Show when={items().length}>
            {' '}
            <button class="linkish" aria-expanded={open()} aria-controls={id()} onClick={() => setOpen(!open())}>
              {plural(items().length, 'detail')}
            </button>
          </Show>
        </div>
        <Show when={props.v.fix}>
          {(fix) => (
            <div class="vital-fix">
              <Text text={fix()} />
            </div>
          )}
        </Show>
        <Show when={items().length}>
          <ul class="problems" id={id()} hidden={!open()}>
            <For each={items()}>
              {(item) => (
                <li>
                  <Text text={item} />
                </li>
              )}
            </For>
          </ul>
        </Show>
      </div>
    </div>
  );
}

type Target = { machine: string; registration: string; provider: string; name: string };
type Pending = Target & { id: string; url: string; binding: string; needsCode: boolean; userCode: string | null };

function Machine(props: { machine: Watched; disabled: boolean; start: (target: Target) => void }) {
  const machine = () => props.machine;
  const labels = { ok: 'OK', expiring: 'Sign-in ending soon', unverified: 'Unverified', needsSignIn: 'Sign in again' };
  const problem = () => machine().problem;
  const attention = () => machine().logins.some((row) => row.state !== 'ok');
  return (
    <div class="vital">
      <span class={`dot ${problem() ? 'bad' : attention() ? 'warn' : 'good'}`} />
      <div class="vital-body">
        <div>
          <b>{machine().name}</b> {machine().origin}
        </div>
        <div class="vital-fix">Last reached {ago(machine().updated, now())}</div>
        <Show when={machine().fingerprint}>
          {(pin) => <details><summary>Pinned certificate</summary><code>{pin()}</code></details>}
        </Show>
        <Show when={problem()}>{problem()}</Show>
        <Show when={!problem() && !machine().logins.length}>No logins visible to this key</Show>
        <For each={machine().logins}>
          {(login) => (
            <div>
              <code>{login.provider}/{login.name}</code> · {labels[login.state]}
              <Show when={login.refreshTokenExpiresAt}>{(end) => ` · ${date(end())}`}</Show>
              <Show when={!login.canRelogin && login.state !== 'ok'}> · Sign in on {machine().name}</Show>
              <Show when={login.canRelogin}>
                {' '}
                <button
                  class="linkish"
                  disabled={props.disabled}
                  onClick={() => props.start({ machine: machine().name, registration: machine().registration, provider: login.provider, name: login.name })}
                >
                  Sign in
                </button>
              </Show>
            </div>
          )}
        </For>
        <RemoveWatch machine={machine()} disabled={props.disabled} />
      </div>
    </div>
  );
}

export function Health(props: { state: State }) {
  const [level, setLevel] = createSignal<Level>();
  const checks = () => props.state.health.vitals;
  const counts = createMemo(() => {
    const totals = { ok: 0, info: 0, warn: 0, bad: 0 };
    for (const check of checks()) totals[check.level]++;
    return totals;
  });
  const visible = () => checks().filter((v) => !level() || v.level === level());
  const [pending, setPending] = createSignal<Pending>();
  const [busy, setBusy] = createSignal(false);
  const [code, setCode] = createSignal('');
  const start = async (target: Target) => {
    setBusy(true);
    setCode('');
    try {
      const result = await api<Pending>('/api/watch/login', target);
      setPending({ ...result, ...target });
    } catch (error) {
      toast((error as Error).message, true);
    } finally {
      setBusy(false);
    }
  };
  const finish = async (login: Pending) => {
    setBusy(true);
    try {
      const { machine, id, binding } = login;
      await api('/api/watch/login/finish', { machine, id, binding, code: code().trim() || null });
      toast(`Signed in to ${login.provider}/${login.name} on ${machine}`);
    } catch (error) {
      toast((error as Error).message, true);
    } finally {
      setCode('');
      setPending(undefined);
      setBusy(false);
      await load();
    }
  };
  return (
    <div class="health">
      <div class="health-line">
        <div class="check-heading">
          <h2>{plural(checks().length, 'check')}</h2>
          <button class="btn" onClick={() => act('/api/refresh', {})} title="Renew tokens due for refresh">
            Refresh tokens
          </button>
        </div>
        <div class="check-summary" role="group" aria-label="Filter checks by status">
          <For each={Object.keys(levels) as Level[]}>
            {(key) => (
              <button type="button" class={key} aria-pressed={key === level()} disabled={!counts()[key] && key !== level()}
                onClick={() => setLevel(key === level() ? undefined : key)}>
                <span>{levels[key]}</span>
                <b>{counts()[key]}</b>
                <i><i style={{ width: 100 * counts()[key] / (checks().length || 1) + '%' }} /></i>
              </button>
            )}
          </For>
        </div>
        <Show when={level()}>
          <div class="check-reset">
            {plural(visible().length, 'check')} shown
            <button type="button" class="linkish" onClick={() => setLevel(undefined)}>Show all</button>
          </div>
        </Show>
        <For each={visible()}>{(v) => <Row v={v} />}</For>
        <Show when={props.state.watched || props.state.watchError}>
          <h2 class="machine-title">Watched machines</h2>
        </Show>
        <Show when={props.state.watched}><AddWatch disabled={busy() || !!pending()} /></Show>
        <Show when={props.state.watchError}><div>{props.state.watchError}</div></Show>
        <For each={props.state.watched}>
          {(machine) => <Machine machine={machine} start={start} disabled={busy() || !!pending()} />}
        </For>
        <Show when={pending()}>
          {(login) => (
            <div class="vital">
              <div class="vital-body">
                <b>Sign in to {login().provider}/{login().name} on {login().machine}</b>
                <a href={login().url} target="_blank" rel="noopener noreferrer">Open the provider in a new tab</a>
                <Show when={login().userCode}>{(value) => <span>Enter <code>{value()}</code> there.</span>}</Show>
                <form class="inline" onSubmit={(event) => { event.preventDefault(); void finish(login()); }}>
                  <Show when={login().needsCode}>
                    <input type="password" autocomplete="off" placeholder="Paste authorization code" aria-label="Authorization code"
                      value={code()} onInput={(event) => setCode(event.currentTarget.value)} />
                  </Show>
                  <button class="btn go" disabled={busy() || (login().needsCode && !code().trim())}>
                    {busy() ? 'Waiting for sign-in' : 'Finish sign-in'}
                  </button>
                  <button class="btn" type="button" disabled={busy()} onClick={() => { setCode(''); setPending(undefined); }}>Close</button>
                </form>
              </div>
            </div>
          )}
        </Show>
        <div class="store-path">
          <span>
            Store <code>{props.state.store}</code>
          </span>
        </div>
      </div>
    </div>
  );
}
