import { createEffect, createSignal, For, onCleanup, onMount, Show } from 'solid-js';
import { api } from '../api';
import { store } from '../state';
import { moved, preview, type Peer, type Settings } from '../mesh';
import './mesh.css';

const label = (name: string) => (name === 'local' ? 'This machine' : name);
const checks = [
  ['connection', 'Connection fails'],
  ['quota', 'Quota exhausted'],
  ['unavailable', 'Provider unavailable'],
] as const;

export function Mesh() {
  const [data, setData] = createSignal<Settings>();
  const [busy, setBusy] = createSignal(false);
  const [readError, setReadError] = createSignal('');
  const [actionError, setActionError] = createSignal('');
  const [peers, setPeers] = createSignal(false);
  const [draft, setDraft] = createSignal<Pick<Settings, 'order' | 'fallback' | 'version'>>();
  const route = () => draft() ?? data()!;
  const proxy = () => store.s!.proxy;
  const peer = (name: string) => data()?.peers.find((p) => p.name === name);
  let generation = 0;
  let reading = false;
  async function fetchState(action?: Record<string, unknown>) {
    if (busy() || (!action && reading) || store.s!.remote.here) return false;
    const seq = ++generation;
    reading = !action;
    if (action) setBusy(true);
    try {
      const result = await api<Settings>('/api/mesh', action ? { version: route().version, ...action } : {});
      if (seq !== generation) return false;
      setData(result);
      setReadError('');
      if (action) {
        setDraft(undefined);
        setActionError('');
      }
      return true;
    } catch (e) {
      if (generation === seq) {
        const message = (e as Error).message;
        if (action) setActionError(message);
        else setReadError(message);
      }
      return false;
    } finally {
      if (seq === generation) reading = false;
      if (action) setBusy(false);
    }
  }
  onMount(() => {
    void fetchState();
    const timer = setInterval(() => void fetchState(), 5000);
    onCleanup(() => clearInterval(timer));
  });
  const edit = (order: string[], fallback = route().fallback) =>
    setDraft({ version: route().version, order, fallback });
  const [login, setLogin] = createSignal('');
  const [scenario, setScenario] = createSignal('healthy');
  const [pairing, setPairing] = createSignal<{ version: string; peer?: Peer }>();
  const [removing, setRemoving] = createSignal<{ version: string; name: string }>();
  const startPair = (peer?: Peer) => {
    setRemoving(undefined);
    setPairing({ version: data()!.version, peer });
  };
  const pair = async (e: SubmitEvent & { currentTarget: HTMLFormElement }, version: string, replace: boolean) => {
    e.preventDefault();
    const form = new FormData(e.currentTarget);
    if (await fetchState({ action: 'pair', replace, version, ...Object.fromEntries(form) })) {
      setPairing(undefined);
      setPeers(false);
    }
  };
  return (
    <div class="page mesh">
      <header class="page-head">
        <div>
          <h1>Proxy mesh</h1>
          <p class="page-sub">Tools connect to the local gateway. Each request can travel one hop.</p>
        </div>
        <div class="seg" role="group" aria-label="Proxy mesh">
          <button aria-pressed={!peers()} onClick={() => setPeers(false)}>
            Routes
          </button>
          <button aria-pressed={peers()} disabled={!!draft()} onClick={() => setPeers(true)}>
            Peers {data()?.peers.length}
          </button>
        </div>
      </header>
      <Show when={store.s!.remote.here}>
        <p>Open the local page to manage the mesh.</p>
      </Show>
      <Show when={readError()}>
        <div class="note" role="alert">
          {readError()}{' '}
          <button class="linkish" disabled={busy()} onClick={() => void fetchState()}>
            Retry
          </button>
        </div>
      </Show>
      <Show when={actionError()}>
        <div class="note" role="alert">
          {actionError()}{' '}
          <button
            class="linkish"
            onClick={() => {
              setActionError('');
              setDraft(undefined);
              setRemoving(undefined);
              setPairing(undefined);
              void fetchState();
            }}
          >
            Reload and discard edits
          </button>
        </div>
      </Show>
      <Show when={data()}>
        <Show when={!proxy().running}>
          <p class="note">
            Start the <a href="#/proxy">API proxy</a> to use this gateway.
          </p>
        </Show>
        <Show
          when={!peers()}
          fallback={
            <div class="mesh-grid">
              <section>
                <div class="mesh-line">
                  <h2>Paired machines</h2>
                  <button class="btn go" onClick={() => startPair()}>
                    Add peer
                  </button>
                </div>
                <p>Enable a dedicated incoming key on the other machine first. Provider credentials stay there.</p>
                <For each={data()!.peers.map((p) => p.name)}>
                  {(name) => {
                    const p = () => peer(name)!;
                    const cap = () => p().capabilities;
                    const last = () => data()!.order.length === 1 && data()!.order[0] === name;
                    return (
                      <div class="mesh-rule">
                        <div class="mesh-line">
                          <b>{name}</b>
                          <small>{p().error ?? (cap() ? p().ms + ' ms · v' + cap()!.version : 'Checking')}</small>
                        </div>
                        <code>{p().url}</code> {p().pinned && ' · Pinned certificate'}
                        <Show when={cap()}>
                          {(c) => (
                            <details>
                              <summary>
                                {[...c().providers, ...c().aliases].join(', ') || 'No active providers'}
                              </summary>
                              <p>{c().formats.join(', ')} · Streaming</p>
                              <p>
                                {c()
                                  .models.map((m) => m[1])
                                  .join(', ')}
                              </p>
                              <Show when={c().fallback}>
                                <p>Other model names use the key’s fallback alias.</p>
                              </Show>
                            </details>
                          )}
                        </Show>
                        <div class="mesh-line">
                          <button class="btn" onClick={() => startPair(p())}>
                            Replace key
                          </button>
                          <Show
                            when={removing()?.name === name}
                            fallback={
                              <button
                                class="btn"
                                disabled={busy() || last()}
                                onClick={() => {
                                  setPairing(undefined);
                                  setRemoving({ version: data()!.version, name });
                                }}
                              >
                                Remove
                              </button>
                            }
                          >
                            <button class="btn" onClick={() => setRemoving(undefined)}>
                              Cancel
                            </button>
                            <button
                              class="btn danger"
                              disabled={busy() || last()}
                              onClick={async () => {
                                if (await fetchState({ action: 'remove', ...removing()! })) {
                                  setRemoving(undefined);
                                  setPairing(undefined);
                                  if (login() === name) setLogin('');
                                }
                              }}
                            >
                              Confirm removal
                            </button>
                          </Show>
                        </div>
                        <Show when={last()}>
                          <p>Save another destination in Routes before removing this peer.</p>
                        </Show>
                      </div>
                    );
                  }}
                </For>
                <Show when={pairing()} keyed>
                  {(target) => (
                    <form class="mesh-rule" onSubmit={(e) => pair(e, target.version, !!target.peer)}>
                      <h3>{target.peer ? 'Replace peer credentials' : 'Add a peer'}</h3>
                      <label>
                        Name
                        <input name="name" required readOnly={!!target.peer} value={target.peer?.name ?? ''} />
                      </label>
                      <label>
                        Proxy URL
                        <input
                          name="url"
                          required
                          type="url"
                          placeholder="https://server.example:8317"
                          value={target.peer?.url ?? ''}
                        />
                      </label>
                      <label>
                        Proxy key
                        <input type="password" autocomplete="new-password" name="key" required />
                      </label>
                      <label>
                        SHA-256 fingerprint for a self-signed certificate
                        <input name="pin" required={!!target.peer?.pinned} />
                      </label>
                      <p>
                        Verify the fingerprint on the peer. Pairing a new peer puts it first and sends matching requests
                        there.
                      </p>
                      <div class="mesh-line">
                        <button type="button" class="btn" onClick={() => setPairing(undefined)}>
                          Cancel
                        </button>
                        <button class="btn go" disabled={busy()}>
                          {target.peer ? 'Verify and replace' : 'Pair and prefer'}
                        </button>
                      </div>
                    </form>
                  )}
                </Show>
              </section>
              <section>
                <h2>Incoming access</h2>
                <p>
                  Create a dedicated key in <a href="#/proxy">API proxy</a>. Enable it here to accept mesh requests.
                  Removing mesh access leaves ordinary API access intact.
                </p>
                <For each={proxy().keys.filter((k) => !k.relogin)}>
                  {(key) => {
                    const allowed = () => Object.hasOwn(data()!.incoming, key.id);
                    const permit = (allow: boolean, share: boolean) =>
                      fetchState({ action: 'permission', id: key.id, allow, share });
                    return (
                      <div class="mesh-rule">
                        <label>
                          <input
                            type="checkbox"
                            checked={allowed()}
                            disabled={busy()}
                            onChange={(e) => {
                              const v = e.currentTarget.checked;
                              e.currentTarget.checked = !v;
                              void permit(v, false);
                            }}
                          />{' '}
                          {key.name} {key.scope ? '(scoped)' : '(unrestricted)'}
                        </label>
                        <Show when={allowed()}>
                          <label>
                            <input
                              type="checkbox"
                              checked={data()!.incoming[key.id]}
                              disabled={busy()}
                              onChange={(e) => {
                                const v = e.currentTarget.checked;
                                e.currentTarget.checked = !v;
                                void permit(true, v);
                              }}
                            />{' '}
                            Share destination names and priority
                          </label>
                        </Show>
                      </div>
                    );
                  }}
                </For>
              </section>
            </div>
          }
        >
          <div class="mesh-grid">
            <section>
              <div class="mesh-line">
                <h2>Default route</h2>
                <select
                  aria-label="Add destination"
                  disabled={busy()}
                  onChange={(e) => {
                    const name = e.currentTarget.value;
                    e.currentTarget.value = '';
                    if (name === '') return;
                    if (name === '+') {
                      setPeers(true);
                      startPair();
                    } else edit([...route().order, name]);
                  }}
                >
                  <option value="" disabled selected>
                    ＋ Destination
                  </option>
                  <For each={['local', ...data()!.peers.map((p) => p.name)].filter((n) => !route().order.includes(n))}>
                    {(n) => <option value={n}>{label(n)}</option>}
                  </For>
                  <Show when={!draft()}>
                    <option value="+">Pair a new peer…</option>
                  </Show>
                </select>
              </div>
              <p>Drag or use the arrows to change priority. Scoped client keys stay local.</p>
              <Board
                order={route().order}
                peers={data()!.peers}
                edit={edit}
                busy={busy()}
                port={proxy().running ?? proxy().port}
              />
              <div class="mesh-rule">
                <h2>Failover</h2>
                <p>Skip destinations without a matching capability. Switch on these failures only before execution.</p>
                <div class="mesh-checks">
                  <For each={checks}>
                    {([id, title]) => (
                      <label>
                        <input
                          type="checkbox"
                          disabled={busy()}
                          checked={route().fallback[id]}
                          onChange={(e) => edit(route().order, { ...route().fallback, [id]: e.currentTarget.checked })}
                        />{' '}
                        {title}
                      </label>
                    )}
                  </For>
                </div>
              </div>
              <Show when={draft()}>
                <div class="mesh-line mesh-rule">
                  <button class="btn" disabled={busy()} onClick={() => setDraft(undefined)}>
                    Discard
                  </button>
                  <button
                    class="btn go"
                    disabled={busy()}
                    onClick={() => void fetchState({ action: 'route', ...draft() })}
                  >
                    Save route
                  </button>
                </div>
              </Show>
            </section>
            <section>
              <h2>Test route</h2>
              <p>Simulate sign-ins and failures without sending a request.</p>
              <label>
                Provider logins
                <select value={login()} onChange={(e) => setLogin(e.currentTarget.value)}>
                  <option value="">All machines</option>
                  <For each={['local', ...data()!.peers.map((p) => p.name)]}>
                    {(n) => <option value={n}>{label(n)} only</option>}
                  </For>
                </select>
              </label>
              <label>
                Scenario
                <select
                  aria-label="Simulated failure"
                  value={scenario()}
                  onChange={(e) => setScenario(e.currentTarget.value)}
                >
                  <option value="healthy">Healthy</option>
                  <option value="connection">First destination unreachable</option>
                  <option value="offline">All peers offline</option>
                  <option value="quota">First destination out of quota</option>
                  <option value="unavailable">First provider unavailable</option>
                  <option value="stream">Disconnect mid-stream</option>
                </select>
              </label>
              <div role="status" class="mesh-result">
                {preview(route().order, route().fallback, scenario(), login()).join(' → ')}
              </div>
              <h2>Recent attempts</h2>
              <For each={data()!.log} fallback={<p>No mesh requests since startup.</p>}>
                {(entry) => (
                  <div class="mesh-line mesh-attempt">
                    <small>{new Date(entry.at).toLocaleTimeString()}</small>
                    <b>{label(entry.destination)}</b>
                    <small>{entry.outcome}</small>
                  </div>
                )}
              </For>
            </section>
          </div>
        </Show>
      </Show>
    </div>
  );
}

function Board(
  props: Pick<Settings, 'order' | 'peers'> & { port: number; edit: (order: string[]) => void; busy: boolean },
) {
  let board!: HTMLDivElement, source!: HTMLDivElement, targets!: HTMLDivElement, links!: SVGSVGElement;
  let frame = 0;
  let drag: { order: string[]; row: HTMLElement; from: number; to: number; y: number; pointer: number } | undefined;
  const rows = () => Array.from(targets.children) as HTMLElement[];
  const reduced = () => matchMedia('(prefers-reduced-motion: reduce)').matches;
  function draw() {
    const rect = board.getBoundingClientRect(),
      start = source.getBoundingClientRect();
    const narrow = start.width > rect.width * 0.8;
    const x = narrow ? 11 : start.right - rect.left,
      y = narrow ? start.bottom - rect.top : start.top + start.height / 2 - rect.top;
    rows().forEach((el, i) => {
      const end = el.firstElementChild!.getBoundingClientRect();
      const tx = end.left - rect.left,
        ty = end.top + end.height / 2 - rect.top;
      const path = narrow
        ? `M${x} ${y}V${ty - 9}q0 9 9 9H${tx}`
        : `M${x} ${y}C${x + (tx - x) * 0.58} ${y} ${tx - (tx - x) * 0.58} ${ty} ${tx} ${ty}`;
      const edge = links.children[i];
      edge?.firstElementChild?.setAttribute('d', path);
      edge?.lastElementChild?.setAttribute('cx', String(tx));
      edge?.lastElementChild?.setAttribute('cy', String(ty));
    });
  }
  function follow() {
    cancelAnimationFrame(frame);
    draw();
    if (rows().some((el) => el.getAnimations().length)) frame = requestAnimationFrame(follow);
  }
  onMount(() => {
    const observer = new ResizeObserver(draw);
    observer.observe(board);
    observer.observe(targets);
    onCleanup(() => {
      observer.disconnect();
      cancelAnimationFrame(frame);
    });
  });
  function move(from: number, to: number, control?: HTMLButtonElement) {
    const before = new Map(rows().map((el) => [el, el.getBoundingClientRect().top]));
    const moving = rows()[from];
    for (const el of rows()) {
      el.getAnimations().forEach((a) => a.cancel());
      el.style.transform = '';
      el.style.zIndex = el === moving ? '2' : '';
    }
    const next = moved(props.order, from, to);
    if (from !== to) props.edit(next);
    queueMicrotask(() => {
      if (!board.isConnected) return;
      if (control) {
        const nextControl = control.disabled ? moving.querySelector<HTMLButtonElement>('.mesh-arrows button:enabled') : control;
        nextControl?.focus({ preventScroll: true });
      }
      if (!reduced())
        for (const el of rows()) {
          const delta = (before.get(el) ?? 0) - el.getBoundingClientRect().top;
          if (Math.abs(delta) < 1) continue;
          el.animate(
            [
              { transform: 'translateY(' + delta + 'px)' },
              { transform: 'translate(' + (el === moving ? -7 : 4) + 'px,' + delta * 0.5 + 'px)' },
              { transform: 'none' },
            ],
            { duration: 370, easing: 'cubic-bezier(.27,.58,.25,1)' },
          );
        }
      follow();
    });
  }
  function start(e: PointerEvent, from: number) {
    if (drag || props.busy || e.button !== 0 || props.order.length < 2) return;
    const row = rows()[from];
    targets.setPointerCapture(e.pointerId);
    for (const el of rows()) el.getAnimations().forEach((a) => a.cancel());
    drag = { order: props.order, from, to: from, row, y: e.clientY, pointer: e.pointerId };
    row.classList.add('dragging');
  }
  function track(e: PointerEvent) {
    if (!drag || drag.pointer !== e.pointerId) return;
    const { row, from, y } = drag;
    const dy = e.clientY - y,
      mid = row.offsetTop + row.offsetHeight / 2 + dy;
    row.style.transform = 'translateY(' + dy + 'px)';
    let to = from;
    rows().forEach((el, i) => {
      const center = el.offsetTop + el.offsetHeight / 2;
      if (i < from && mid <= center) to = Math.min(i, to);
      if (i > from && mid >= center) to = Math.max(i, to);
      el.classList.remove('above', 'below');
    });
    if (to !== from) rows()[to].classList.add(to < from ? 'above' : 'below');
    drag.to = to;
    draw();
  }
  function clearDrag() {
    if (!drag) return;
    const { row, pointer } = drag;
    drag = undefined;
    row.classList.remove('dragging');
    for (const el of rows()) el.classList.remove('above', 'below');
    if (targets.hasPointerCapture(pointer)) targets.releasePointerCapture(pointer);
  }
  createEffect(() => {
    const order = props.order;
    if (drag && (drag.order.length !== order.length || drag.order.some((name, i) => order[i] !== name))) {
      drag.row.style.transform = '';
      clearDrag();
    }
    queueMicrotask(() => {
      if (board.isConnected) draw();
    });
  });
  function finish(e: PointerEvent) {
    if (!drag || e.pointerId !== drag.pointer) return;
    const { from, to } = drag;
    clearDrag();
    move(from, e.type === 'pointerup' ? to : from);
  }
  return (
    <div class="mesh-board" ref={board}>
      <svg ref={links} width="100%" height="100%" aria-hidden="true">
        <For each={props.order}>
          {(_, i) => (
            <g classList={{ preferred: i() === 0 }}>
              <path fill="none" />
              <circle r="3" stroke="none" />
            </g>
          )}
        </For>
      </svg>
      <div class="mesh-source" ref={source}>
        <svg viewBox="0 0 24 24" width="40" height="40" aria-hidden="true">
          <path d="M3 4h18v13H3zM1 20h22M8 8l2 2-2 2m4 0h4" />
        </svg>
        <h2>Local gateway</h2>
        <code>127.0.0.1:{props.port}</code>
      </div>
      <div
        class="mesh-list"
        ref={targets}
        onPointerMove={track}
        onPointerUp={finish}
        onPointerCancel={finish}
        onLostPointerCapture={finish}
      >
        <For each={props.order}>
          {(name, index) => {
            const p = () => props.peers.find((p) => p.name === name);
            const [open, setOpen] = createSignal(false);
            const route = () => p()?.capabilities?.route;
            return (
              <div class="mesh-destination" classList={{ preferred: index() === 0 }}>
                <div class="mesh-target">
                  <span class="grip" aria-hidden="true" onPointerDown={(e) => start(e, index())}>
                    ⠿
                  </span>
                  <span class="ordinal">{index() + 1}</span>
                  <svg width="20" height="20" viewBox="0 0 24 24" aria-hidden="true">
                    <path
                      d={
                        name === 'local'
                          ? 'M5 5h14v14H5zM9 9h6v6H9zM8 2v3m8-3v3M8 19v3m8-3v3M2 8h3m-3 8h3m14-8h3m-3 8h3'
                          : 'M3 3h18v7H3zM3 14h18v7H3zM6 6.5h2M6 17.5h2'
                      }
                    />
                  </svg>
                  <div class="mesh-name">
                    <div>
                      <b>{label(name)}</b>
                      <Show when={name !== 'local'}>
                        <button
                          class="expand"
                          aria-label={'Routes on ' + name}
                          aria-expanded={open()}
                          onClick={() => setOpen(!open())}
                        >
                          {open() ? '−' : '+'}
                        </button>
                      </Show>
                    </div>
                    <small classList={{ warn: !!p()?.error }}>
                      {name === 'local'
                        ? 'Local'
                        : (p()?.error ?? (p()?.capabilities ? 'Reachable · ' + p()!.ms + ' ms' : 'Checking'))}
                    </small>
                  </div>
                  <div class="mesh-arrows">
                    <button
                      aria-label={'Move up ' + label(name)}
                      disabled={props.busy || !index()}
                      onClick={(e) => move(index(), index() - 1, e.currentTarget)}
                    >
                      ⌃
                    </button>
                    <button
                      aria-label={'Move down ' + label(name)}
                      disabled={props.busy || index() === props.order.length - 1}
                      onClick={(e) => move(index(), index() + 1, e.currentTarget)}
                    >
                      ⌄
                    </button>
                    <button
                      aria-label={'Remove ' + label(name) + ' from route'}
                      disabled={props.busy || props.order.length === 1}
                      onClick={() => props.edit(props.order.filter((n) => n !== name))}
                    >
                      ×
                    </button>
                  </div>
                </div>
                <div class="mesh-own" classList={{ open: open() }} aria-hidden={!open()}>
                  <div>
                    <div>
                      <h3>Default route on {name}</h3>
                      <Show
                        when={route()}
                        fallback={
                          <p>
                            {p()?.capabilities
                              ? 'This peer does not share its route.'
                              : 'Waiting for a capability report.'}
                          </p>
                        }
                      >
                        <p>
                          {route()!
                            .map((n) => (n === 'local' ? name + ' (local)' : n))
                            .join(' → ')}
                        </p>
                        <small>Only for tools on {name}. Forwarded requests stop there.</small>
                      </Show>
                    </div>
                  </div>
                </div>
              </div>
            );
          }}
        </For>
      </div>
    </div>
  );
}
