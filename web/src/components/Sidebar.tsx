import { createEffect, createSignal, For, onCleanup, onMount, Show, type JSX } from 'solid-js';
import { act, leave, store } from '../state';
import { href, route, type Route } from '../route';
import type { Provider } from '../types';
import { autoOn, inUse, liveOf, tightest } from '../windows';
import { usedTone } from '../format';
import { healthTone } from './Health';
import { Meter } from './Meter';
import { ProviderIcon } from './ProviderIcon';
import { api } from '../api';
import { noteVersions, updates, type Checked } from '../updates';
import { SkinSwitch } from './SkinSwitch';
import { ThemeSwitch } from './ThemeSwitch';

const here = (r: Route) => {
  const now = route();
  return now.page === r.page && (r.page !== 'cli' || (now.page === 'cli' && now.id === r.id));
};

function CliLink(props: { p: Provider }) {
  const s = () => store.s!;
  const active = () => s().credentials.find((c) => c.provider === props.p.id && c.active);
  const live = () => liveOf(s(), props.p.id);
  const w = () => {
    const c = active();
    return c ? tightest(s(), c) : null;
  };
  const auto = () => autoOn(s(), props.p.id);
  const r: Route = { page: 'cli', id: props.p.id, tab: 'logins' };
  return (
    <a class="nav-cli" href={href(r)} aria-current={here(r) ? 'page' : undefined}>
      <ProviderIcon provider={props.p.id} size={22} />
      <span class="nav-cli-text">
        <span class="nav-name">
          {props.p.name}
          <Show when={auto()}>
            <span class="auto-tag" title="Auto mode is on">
              auto
            </span>
          </Show>
        </span>
        <span class="nav-sub">
          {active()?.name ?? (live()?.state === 'signed_out' ? 'signed out' : 'no stored login in use')}
          <Show when={w()}>
            {(x) => <b title={`${active()!.name}'s ${x().title.toLowerCase()} window`}>{x().usedPercent}%</b>}
          </Show>
        </span>
        <Show when={w()}>{(x) => <Meter fraction={x().usedPercent / 100} tone={usedTone(x().usedPercent)} />}</Show>
      </span>
    </a>
  );
}

const PLACES: Record<Exclude<Route['page'], 'cli'>, string> = {
  overview: 'Overview',
  usage: 'Usage',
  quota: 'Quota',
  routing: 'Routing',
  proxy: 'API proxy',
  remote: 'Remote access',
  log: 'Log',
  status: 'Status',
  versions: 'Versions',
};

function PlaceLink(props: { to: Exclude<Route, { page: 'cli' }>; icon: string; children?: JSX.Element }) {
  return (
    <a class="nav-item" href={href(props.to)} aria-current={here(props.to) ? 'page' : undefined}>
      <svg viewBox="0 0 20 20" aria-hidden="true">
        <path d={props.icon} />
      </svg>
      {PLACES[props.to.page]}
      {props.children}
    </a>
  );
}

function NavGroup(props: { id: string; title: string; children: JSX.Element }) {
  return (
    <div class={`nav-group nav-${props.id}`} role="group" aria-labelledby={`nav-${props.id}`}>
      <h2 class="nav-title" id={`nav-${props.id}`}>
        {props.title}
      </h2>
      {props.children}
    </div>
  );
}

export function Sidebar(props: { onAdd: () => void }) {
  const s = () => store.s!;
  const tone = () => healthTone(s());
  // The server keeps GitHub's answer a quarter of an hour, so asking often
  // costs GitHub nothing more; a failed check leaves the dot as it was.
  const checkUpdates = () =>
    api<Checked>('/api/versions')
      .then(noteVersions)
      .catch(() => {});
  onMount(() => {
    checkUpdates();
    const every = setInterval(checkUpdates, 30 * 60_000);
    onCleanup(() => clearInterval(every));
  });
  const [open, setOpen] = createSignal(false);
  const place = () => {
    const r = route();
    return r.page === 'cli' ? (s().providers.find((p) => p.id === r.id)?.name ?? '') : PLACES[r.page];
  };
  createEffect(() => {
    route();
    setOpen(false);
  });
  const escape = (e: KeyboardEvent) => e.key === 'Escape' && setOpen(false);
  window.addEventListener('keydown', escape);
  onCleanup(() => window.removeEventListener('keydown', escape));
  return (
    <nav
      class="side"
      classList={{ open: open() }}
      aria-label="remuda"
      onClick={(e) => {
        const at = e.target as Element;
        if (open() && !at.closest('.menu-btn') && (!at.closest('.side-menu') || at.closest('a'))) setOpen(false);
      }}
    >
      <a class="side-brand" href={href({ page: 'overview' })}>
        <img src="/favicon.svg" alt="" width="30" height="30" />
        <span>remuda</span>
      </a>
      <span class="side-here">{place()}</span>
      <button
        class="menu-btn"
        aria-label="Menu"
        aria-expanded={open()}
        aria-controls="side-menu"
        onClick={() => setOpen(!open())}
      >
        <svg viewBox="0 0 20 20" aria-hidden="true">
          <path d="M3 3h5v5H3zM12 3h5v5h-5zM3 12h5v5H3zM12 12h5v5h-5z" />
        </svg>
      </button>
      <Show when={open()}>
        <div class="menu-scrim" />
      </Show>
      <div class="side-menu" id="side-menu">
        <div class="nav-group nav-top">
          <PlaceLink to={{ page: 'overview' }} icon="M3 3h6v6H3zM11 3h6v6h-6zM3 11h6v6H3zM11 11h6v6h-6z" />
        </div>
        <Show when={inUse(s()).length}>
          <NavGroup id="clis" title="CLIs">
            <For each={inUse(s())}>{(p) => <CliLink p={p} />}</For>
          </NavGroup>
        </Show>
        <NavGroup id="figures" title="Figures">
          <PlaceLink to={{ page: 'usage', tab: 'spend' }} icon="M3 17V9M8 17V4M13 17v-6M18 17V7" />
          <PlaceLink to={{ page: 'quota', id: null }} icon="M3 4v13h14M5 13l4-4 3 3 5-6" />
        </NavGroup>
        <NavGroup id="access" title="Access">
          <PlaceLink to={{ page: 'routing' }} icon="M3 10h4c4 0 2-6 6-6h4m-3-3 3 3-3 3M7 10c4 0 2 6 6 6h4m-3-3 3 3-3 3" />
          <Show when={s().proxy}>
            <PlaceLink to={{ page: 'proxy' }} icon="M3 7h12l-3-3M17 13H5l3 3">
              <span class="nav-dot" classList={{ good: !!s().proxy?.enabled }} />
              <span class="sr">{s().proxy?.enabled ? 'on' : 'off'}</span>
            </PlaceLink>
          </Show>
          <PlaceLink to={{ page: 'remote' }} icon="M3 4h14v9H3zM7 17h6M10 13v4">
            <span class="nav-dot" classList={{ good: s().remote.on }} />
            <span class="sr">{s().remote.on ? 'on' : 'off'}</span>
          </PlaceLink>
        </NavGroup>
        <NavGroup id="system" title="System">
          <PlaceLink to={{ page: 'log' }} icon="M4 5h12M4 10h12M4 15h8" />
          <PlaceLink to={{ page: 'status' }} icon="M2 10h4l2-5 4 10 2-5h4">
            <span class={`nav-dot ${tone() || 'good'}`} />
            <span class="sr">{{ '': 'all good', warn: 'needs a look', bad: 'has problems' }[tone()]}</span>
          </PlaceLink>
          <PlaceLink to={{ page: 'versions' }} icon="M10 15V5M6 9l4-4 4 4M4 17h12">
            <Show when={updates().length}>
              <span class="nav-dot new" />
              <span class="sr">{updates().join(' and ')} can be updated</span>
            </Show>
          </PlaceLink>
        </NavGroup>
        <div class="side-foot">
          <button
            class="btn go wide"
            onClick={() => {
              setOpen(false);
              props.onAdd();
            }}
          >
            Add a login
          </button>
          <button
            class="btn wide"
            title="Refresh the logins not in use whose tokens expire within the hour"
            onClick={() => act('/api/refresh', {})}
          >
            Refresh tokens
          </button>
          <Show when={s().remote.session}>
            <button class="btn wide sign-out" onClick={leave}>
              Sign out
            </button>
          </Show>
          <div class="switches">
            <ThemeSwitch />
            <SkinSwitch />
          </div>
        </div>
      </div>
    </nav>
  );
}
