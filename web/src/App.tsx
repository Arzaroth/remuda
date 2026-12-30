import { createEffect, For, Match, Show, Switch } from 'solid-js';
import { signInAsked } from './api';
import { now, store } from './state';
import { warning } from './signin';
import { go, href, route } from './route';
import { wantsAdd } from './hash';
import type { Provider } from './types';
import { autoOn, inUse, loginsOf } from './windows';
import { AddAccount } from './components/AddAccount';
import { closeSheet, openSheet, sheet } from './sheet';
import { AutoMode, dirty } from './components/AutoMode';
import { Logins } from './components/Group';
import { Glance, GlanceRange } from './components/Glance';
import { Live } from './components/Live';
import { Health } from './components/Health';
import { Log } from './components/Log';
import { Routing } from './components/Routing';
import { Mesh } from './components/Mesh';
import { Proxy } from './components/Proxy';
import { Quota } from './components/Quota';
import { ProviderIcon } from './components/ProviderIcon';
import { Remote } from './components/Remote';
import { Sidebar } from './components/Sidebar';
import { SignIn } from './components/SignIn';
import { Strip, Tile } from './components/Strip';
import { Toast } from './components/Toast';
import { Usage } from './components/Usage';
import { Versions } from './components/Versions';

function AutoBadge(props: { p: Provider }) {
  const on = () => autoOn(store.s!, props.p.id);
  return (
    <a class="auto-badge" classList={{ on: on() }} href={href({ page: 'cli', id: props.p.id, tab: 'automation' })}>
      {on() ? 'Auto mode on' : 'Auto mode off'}
    </a>
  );
}

function CliPage(props: { p: Provider; tab: 'logins' | 'automation' }) {
  const active = () => store.s!.credentials.find((c) => c.provider === props.p.id && c.active);
  const count = () => loginsOf(store.s!, props.p.id).length;
  return (
    <div class="page">
      <header class="page-head">
        <ProviderIcon provider={props.p.id} size={40} />
        <div>
          <h1>{props.p.name}</h1>
          <p class="page-sub">
            <Show when={active()} fallback={<>No stored login in use, </>}>
              <b class="spec">{active()!.name}</b> in use,{' '}
            </Show>
            {count()} {count() === 1 ? 'login' : 'logins'} stored
          </p>
        </div>
        <Show when={props.tab === 'logins'}>
          <AutoBadge p={props.p} />
        </Show>
      </header>
      <nav class="page-tabs" aria-label={props.p.name}>
        <a
          aria-current={props.tab === 'logins' ? 'page' : undefined}
          href={href({ page: 'cli', id: props.p.id, tab: 'logins' })}
        >
          Logins
        </a>
        <a
          aria-current={props.tab === 'automation' ? 'page' : undefined}
          href={href({ page: 'cli', id: props.p.id, tab: 'automation' })}
        >
          Automation
          <Show when={dirty()}>
            <span class="unsaved">unsaved</span>
          </Show>
        </a>
      </nav>
      <Switch>
        <Match when={props.tab === 'logins'}>
          <Tile p={props.p} bare />
          <Logins p={props.p} />
        </Match>
        <Match when={props.tab === 'automation'}>
          <AutoMode providers={[props.p]} />
        </Match>
      </Switch>
    </div>
  );
}

export function App() {
  let dialog!: HTMLDialogElement;
  const providers = () => (store.s ? inUse(store.s) : []);
  const cli = () => {
    const r = route();
    if (r.page !== 'cli' || !store.s) return null;
    const p = store.s.providers.find((x) => x.id === r.id);
    return p ? { p, tab: r.tab } : null;
  };
  const usage = () => {
    const r = route();
    return r.page === 'usage' ? r : null;
  };
  const quota = () => {
    const r = route();
    return r.page === 'quota' ? r : null;
  };
  const openAdd = () => {
    const r = route();
    const id = r.page === 'cli' || r.page === 'quota' ? r.id : null;
    openSheet({ provider: providers().find((p) => p.id === id)?.id ?? providers()[0]?.id });
  };
  let addAsked = wantsAdd(location.search);
  createEffect(() => {
    if (!addAsked || !store.s) return;
    addAsked = false;
    history.replaceState(null, '', location.pathname + location.hash);
    openAdd();
  });
  createEffect(() => {
    const s = sheet();
    if (s && !dialog.open) {
      dialog.showModal();
      dialog.querySelector<HTMLElement>(s.again ? '.btn.go' : '[role="radio"][aria-checked="true"]')?.focus();
    }
    if (!s && dialog.open) dialog.close();
  });
  createEffect(() => {
    const r = route();
    if (r.page === 'cli' && store.s && !store.s.providers.some((p) => p.id === r.id)) go({ page: 'overview' });
    if (r.page === 'quota' && r.id && store.s && !store.s.providers.some((p) => p.id === r.id)) go({ page: 'quota', id: null });
  });
  return (
    <Show when={!signInAsked()} fallback={<SignIn />}>
      <div class="shell">
        <Show when={store.s}>
          <Sidebar onAdd={openAdd} />
        </Show>
        <main>
          <Show
            when={!store.error}
            fallback={<div class="note">{store.error}. Open the link remuda printed when it started.</div>}
          >
            <Show when={store.s}>
              <For each={store.s!.credentials}>
                {(c) => (
                  <Show when={warning(c, now())}>
                    {(message) => (
                      <div class="note inline" role="status">
                        <b class="spec">{c.id}</b> {message()}
                        <Show when={!c.running} fallback={<span>End its remuda run session to sign in.</span>}>
                          <button class="btn go" onClick={() => openSheet({ provider: c.provider, again: c.name })}>
                            Sign in
                          </button>
                        </Show>
                      </div>
                    )}
                  </Show>
                )}
              </For>
              <Switch>
                <Match when={cli()}>{(c) => <CliPage p={c().p} tab={c().tab} />}</Match>
                <Match when={usage()}>{(r) => <Usage tab={r().tab} />}</Match>
                <Match when={quota()}>{(r) => <Quota id={r().id} />}</Match>
                <Match when={route().page === 'routing'}><Routing /></Match>
                <Match when={route().page === 'proxy' && store.s!.proxy}>
                  <div class="page">
                    <Proxy />
                  </div>
                </Match>
                <Match when={route().page === 'mesh'}><Mesh /></Match>
                <Match when={route().page === 'remote'}>
                  <div class="page">
                    <Remote />
                  </div>
                </Match>
                <Match when={route().page === 'log'}>
                  <Log />
                </Match>
                <Match when={route().page === 'versions'}>
                  <Versions />
                </Match>
                <Match when={route().page === 'status'}>
                  <div class="page">
                    <header class="page-head">
                      <div>
                        <h1>Status</h1>
                        <p class="page-sub">
                          What remuda relies on, as <code>remuda doctor</code> checks it
                        </p>
                      </div>
                    </header>
                    <Health state={store.s!} />
                  </div>
                </Match>
                <Match when={true}>
                  <div class="page">
                    <header class="page-head">
                      <div>
                        <h1>Overview</h1>
                        <p class="page-sub">Usage across all logins, including today</p>
                      </div>
                      <GlanceRange />
                    </header>
                    <Glance />
                    <Live />
                    <Strip />
                  </div>
                </Match>
              </Switch>
            </Show>
          </Show>
        </main>
      </div>
      <dialog ref={dialog} class="sheet" aria-labelledby="add-title" onClose={closeSheet}>
        <button class="sheet-close" aria-label="Close" onClick={() => dialog.close()}>
          <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
            <path d="M4 4l8 8M12 4l-8 8" />
          </svg>
        </button>
        <Show when={store.s && sheet()}>{(s) => <AddAccount provider={s().provider} again={s().again} />}</Show>
      </dialog>
      <Toast />
    </Show>
  );
}
