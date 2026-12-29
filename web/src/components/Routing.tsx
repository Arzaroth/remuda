import { batch, createEffect, createSignal, For, Index, onMount, Show } from 'solid-js';
import { createStore, produce, reconcile, unwrap } from 'solid-js/store';
import { rename, type Rules, type Group } from '../routing';
import { scopeLabel, setPicked } from '../proxy';
import { canonical } from '../config';
import { jump } from '../motion';
import { api } from '../api';
import { load, store, toast } from '../state';
import { AutoMode } from './AutoMode';
import { ProviderIcon } from './ProviderIcon';

type Account = { name: string; id: string; provider: string; verified: boolean };
type Loaded = { version: string; pending?: boolean; accounts: Account[]; routing: Rules };
type Decision = {
  matched: string[];
  policies: string[];
  requested?: string;
  selected?: string;
  reason: string;
  candidates: Record<string, string>;
  managed: boolean;
};

const [error, setError] = createSignal('');
const [busy, setBusy] = createSignal(false);
const [saved, setSaved] = createSignal<Loaded>();
const [draft, setDraft] = createStore<{ rules: Rules }>({ rules: {} as Rules });
const dirty = () => saved() && canonical(saved()!.routing) !== canonical(draft.rules);
const edit = (change: (rules: Rules) => void) => setDraft('rules', produce(change));
const toggle = (items: string[], id: string) => {
  if (items.includes(id)) items.splice(items.indexOf(id), 1);
  else items.push(id);
};

function renameInput(kind: 'groups' | 'policies' | 'aliases', index: number, input: HTMLInputElement) {
  edit((r) => {
    if (!rename(r, kind, index, input.value)) {
      input.value = r[kind][index].name;
      toast('Use a unique name with letters, digits, dots, underscores or hyphens.', true);
    }
  });
}

function Accounts(props: { group: Group; toggle: (id: string) => void }) {
  const accounts = () => saved()!.accounts;
  return (
    <div class="chips">
      <For each={accounts()} fallback={<span class="aside">Add a login to choose accounts.</span>}>
        {(a) => (
          <button
            class="chip"
            aria-pressed={props.group.accounts.includes(a.id)}
            disabled={!a.verified && !props.group.accounts.includes(a.id)}
            onClick={() => props.toggle(a.id)}
          >
            <ProviderIcon provider={a.provider} size={15} />
            {a.provider}/{a.name}
            {!a.verified
              ? ' · unverified'
              : props.group.accounts.includes(a.id)
                ? ' · ' + (props.group.accounts.indexOf(a.id) + 1)
                : ''}
          </button>
        )}
      </For>
      <For each={props.group.accounts.filter((id) => !accounts().some((a) => a.id === id))}>
        {(id) => (
          <button class="btn danger" onClick={() => props.toggle(id)}>
            Remove missing {id.slice(0, id.indexOf('/') + 8)}…
          </button>
        )}
      </For>
    </div>
  );
}

function PolicyPicker(props: { value: string; change: (name: string) => void }) {
  return (
    <select aria-label="Policy" value={props.value} onChange={(e) => props.change(e.currentTarget.value)}>
      <option value="">Choose policy</option>
      <For each={draft.rules.policies}>
        {(p) => (
          <option value={p.name} selected={p.name === props.value}>
            {p.name}
          </option>
        )}
      </For>
    </select>
  );
}

function Preview() {
  const [provider, setProvider] = createSignal('claude');
  const [repo, setRepo] = createSignal(false);
  const [query, setQuery] = createSignal('');
  const [login, setLogin] = createSignal('');
  const [answer, setAnswer] = createSignal<{ key: string; decision?: Decision; error?: string }>();
  const request = () =>
    JSON.stringify({
      routing: draft.rules,
      provider: provider(),
      location: { path: repo() ? '' : query(), repository: repo() ? query() : null, login: login() || null },
    });
  const result = () => (answer()?.key === request() ? answer() : undefined);
  const check = async (e: SubmitEvent) => {
    e.preventDefault();
    const key = request();
    try {
      setAnswer({ key, decision: await api<Decision>('/api/routing/preview', JSON.parse(key)) });
    } catch (e) {
      setAnswer({ key, error: (e as Error).message });
    }
  };
  return (
    <form class="auto-card routing-preview" id="route-preview" tabIndex={-1} onSubmit={check}>
      <h2>Preview a launch</h2>
      <div class="route-row">
        <select aria-label="CLI" onChange={(e) => setProvider(e.currentTarget.value)}>
          <option value="claude">Claude Code</option>
          <option value="codex">Codex</option>
        </select>
        <select aria-label="Look up by" onChange={(e) => setRepo(e.currentTarget.value === 'repo')}>
          <option value="path">Local path</option>
          <option value="repo">Repository</option>
        </select>
      </div>
      <input
        required
        aria-label="Preview project"
        placeholder={repo() ? 'github.com/team/project' : '/home/me/work/project'}
        value={query()}
        onInput={(e) => setQuery(e.currentTarget.value)}
      />
      <input
        aria-label="Requested login"
        placeholder="Optional login name"
        value={login()}
        onInput={(e) => setLogin(e.currentTarget.value)}
      />
      <button class="btn go">Preview {!saved()?.version || dirty() ? 'draft' : 'route'}</button>
      <Show when={result()?.error}>
        {(e) => (
          <div class="late" role="alert">
            {e()}
          </div>
        )}
      </Show>
      <Show when={result()?.decision}>
        {(d) => (
          <div class="auto-now route-result" aria-live="polite">
            <For each={d().matched}>
              {(match, i) => (
                <div class="route-path">
                  <span>{match}</span><b>{d().policies[i()]}</b>
                </div>
              )}
            </For>
            <Show when={d().requested}>Requested {d().requested}</Show>
            <strong classList={{ late: !d().selected && d().managed }}>
              {d().selected ?? (d().managed ? 'Refused' : 'Unmanaged')}
            </strong>
            <span>{d().reason}</span>
            <For each={Object.entries(d().candidates)}>
              {([name, note]) => (
                <span class="aside">
                  {name} · {note}
                </span>
              )}
            </For>
          </div>
        )}
      </Show>
      <p class="aside">
        Launch verifies the saved identity again. Repository previews omit local paths and pins. An isolated copy of a
        global login lasts until its access token expires.
      </p>
    </form>
  );
}

function ScopedKey() {
  const [name, setName] = createSignal('');
  const [policy, setPolicy] = createSignal('');
  const [aliases, setAliases] = createSignal<string[]>([]);
  const [fallback, setFallback] = createSignal('');
  const hasPolicy = () => draft.rules.policies.some((p) => p.name === policy());
  createEffect(() => {
    const known = aliases().filter((a) => draft.rules.aliases.some((r) => r.name === a));
    if (known.length !== aliases().length) setAliases(known);
    if (!known.includes(fallback())) setFallback('');
    if (!hasPolicy()) setPolicy('');
  });
  const pick = (name: string) =>
    setAliases((list) => (list.includes(name) ? list.filter((a) => a !== name) : [...list, name]));
  const ready = () => !busy() && !dirty() && name().trim() && aliases().length > 0 && policy() && hasPolicy();
  const create = async () => {
    if (!ready()) return;
    try {
      const key = await api<{ id: string }>('/api/proxy/keys', {
        name: name(),
        scope: { aliases: aliases(), policy: policy(), ...(fallback() ? { fallback: fallback() } : {}) },
      });
      setPicked(key.id);
      await load();
      setName('');
      toast('Key created. Copy it from API proxy.');
    } catch (e) {
      toast((e as Error).message, true);
    }
  };
  return (
    <div class="auto-card" id="route-key" tabIndex={-1}>
      <h2>Scoped access key</h2>
      <p class="aside">
        Each request must name one of its aliases and satisfy both policies. A fallback answers any other model instead
        of refusing it. Copy or revoke keys in{' '}
        <a href="#/proxy">API proxy</a>.
      </p>
      <input
        placeholder="Key name"
        aria-label="Key name"
        value={name()}
        onInput={(e) => setName(e.currentTarget.value)}
      />
      <div class="chips" aria-label="Allowed aliases">
        <For each={draft.rules.aliases}>
          {(a) => (
            <button class="chip" disabled={!a.name} aria-pressed={aliases().includes(a.name)} onClick={() => pick(a.name)}>
              {a.name}
            </button>
          )}
        </For>
      </div>
      <div class="route-row">
        <select aria-label="Fallback alias" value={fallback()} onChange={(e) => setFallback(e.currentTarget.value)}>
          <option value="">No fallback: refuse other models</option>
          <For each={aliases()}>
            {(a) => <option value={a} selected={a === fallback()}>Other models go to {a}</option>}
          </For>
        </select>
        <PolicyPicker value={policy()} change={setPolicy} />
      </div>
      <button class="btn" disabled={!ready()} onClick={create}>
        Create scoped key
      </button>
      <For each={store.s!.proxy.keys.filter((k) => k.scope)}>
        {(k) => (
          <span>
            {k.name} · {scopeLabel(k.scope!)}
          </span>
        )}
      </For>
    </div>
  );
}

export function Routing() {
  const [tab, setTab] = createSignal('Projects');
  const [global, setGlobal] = createSignal('claude');
  const rules = () => draft.rules;
  const fetchRules = async (save = false) => {
    if (busy()) return;
    setBusy(true);
    try {
      const current = await api<Loaded>(
        '/api/routing',
        save ? { version: saved()!.version, routing: unwrap(rules()) } : undefined,
      );
      batch(() => {
        setDraft('rules', reconcile(structuredClone(current.routing)));
        setSaved(current);
      });
      setError('');
      if (save) toast('Routing saved');
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(false);
    }
  };
  onMount(() => {
    if (!dirty()) void fetchRules();
  });
  const policy = () => rules().policies[0]?.name ?? '';
  const sections = () => tab() === 'Projects'
    ? [['groups', 'Account groups', rules().groups.length], ['policies', 'Policies', rules().policies.length],
       ['projects', 'Project rules', rules().projects.length], ['preview', 'Preview', null]] as const
    : [['aliases', 'Model aliases', rules().aliases.length], ['key', 'Scoped key', null]] as const;
  return (
    <div class="page routing">
      <header class="page-head">
        <div>
          <h1>Routing</h1>
          <p class="page-sub">Choose which accounts can run a project or answer a request.</p>
        </div>
      </header>
      <div class="segmented" role="group" aria-label="Routing settings">
        <For each={['Projects', 'API aliases', 'Global auto mode']}>
          {(t) => (
            <button aria-pressed={tab() === t} onClick={() => setTab(t)}>
              {t}
            </button>
          )}
        </For>
      </div>
      <Show when={busy() && !saved() && tab() !== 'Global auto mode'}>
        <p class="aside" role="status">Loading routing settings…</p>
      </Show>
      <Show when={error()}>
        <div role="alert" class="note">
          {error()}{' '}
          <button class="linkish" onClick={() => fetchRules()}>
            Reload and discard edits
          </button>
        </div>
      </Show>
      <Show
        when={tab() === 'Global auto mode'}
        fallback={
          <Show when={saved()}>
            <Show when={!saved()!.version}>
              <div class="note">
                {saved()!.pending
                  ? 'Setup was interrupted. Remuda refuses launches until you finish saving these rules.'
                  : 'Routing is off until you save. Strict mode will refuse unmatched launches through Remuda.'}
              </div>
            </Show>
            <nav class="route-jumps" aria-label="Jump to routing section">
              <For each={sections()}>
                {([id, label, count]) => (
                  <button type="button" disabled={busy()} onClick={() => jump(document.getElementById('route-' + id)!)}>
                    <Show when={count !== null}><b>{count}</b></Show>
                    {label}
                    <svg viewBox="0 0 16 16" aria-hidden="true"><path d="M8 3v10m-5-5 5 5 5-5" /></svg>
                  </button>
                )}
              </For>
            </nav>
            <div class="auto-grid" inert={busy()}>
              <div class="auto-side">
                <Show
                  when={tab() === 'Projects'}
                  fallback={
                    <div class="auto-card" id="route-aliases" tabIndex={-1}>
                      <div class="auto-card-head">
                        <h2>Model aliases</h2>
                        <button
                          class="btn"
                          onClick={() => edit((r) => r.aliases.push({ name: '', policy: policy(), models: [] }))}
                        >
                          Add alias
                        </button>
                      </div>
                      <p class="aside">
                        Enter targets in fallback order, separated by commas. Only list providers and models authorized
                        for this client. Protocol support alone does not grant permission to use a subscription in CI.
                      </p>
                      <Index each={rules().aliases}>
                        {(a, i) => (
                          <div class="route-edit">
                            <div class="route-row">
                              <input
                                aria-label="Alias"
                                placeholder="ocr"
                                value={a().name}
                                onChange={(e) => renameInput('aliases', i, e.currentTarget)}
                              />
                              <PolicyPicker
                                value={a().policy}
                                change={(v) => setDraft('rules', 'aliases', i, 'policy', v)}
                              />
                              <button class="linkish" onClick={() => edit((r) => r.aliases.splice(i, 1))}>
                                Remove
                              </button>
                            </div>
                            <label>
                              <input
                                type="checkbox"
                                checked={!!a().passthrough}
                                onChange={(e) => {
                                  const on = e.currentTarget.checked;
                                  edit((r) => {
                                    r.aliases[i].passthrough = on || undefined;
                                    if (on) r.aliases[i].models = [];
                                  });
                                }}
                              />{' '}
                              Passthrough: the alias is the model's name, such as claude-opus-5-5
                            </label>
                            <Show when={!a().passthrough}>
                              <input
                                aria-label="Ordered targets"
                                placeholder="provider/model, provider/model"
                                value={a().models.join(', ')}
                                onChange={(e) =>
                                  setDraft(
                                    'rules',
                                    'aliases',
                                    i,
                                    'models',
                                    e.currentTarget.value.split(',').map((s) => s.trim()),
                                  )
                                }
                              />
                            </Show>
                          </div>
                        )}
                      </Index>
                    </div>
                  }
                >
                  <div class="auto-card" id="route-groups" tabIndex={-1}>
                    <div class="auto-card-head">
                      <h2>Account groups</h2>
                      <button class="btn" onClick={() => edit((r) => r.groups.push({ name: '', accounts: [] }))}>
                        Add group
                      </button>
                    </div>
                    <p class="aside">
                      Group accounts across providers. Choose them in priority order. Renaming a login keeps its place.
                    </p>
                    <Index each={rules().groups}>
                      {(g, i) => (
                        <div class="route-edit">
                          <div class="route-row">
                            <input
                              aria-label="Group name"
                              placeholder="Group name"
                              value={g().name}
                              onChange={(e) => renameInput('groups', i, e.currentTarget)}
                            />
                            <button
                              class="linkish"
                              disabled={rules().policies.some((p) => p.groups.includes(g().name))}
                              onClick={() => edit((r) => r.groups.splice(i, 1))}
                            >
                              Remove
                            </button>
                          </div>
                          <Accounts group={g()} toggle={(id) => edit((r) => toggle(r.groups[i].accounts, id))} />
                        </div>
                      )}
                    </Index>
                  </div>
                  <div class="auto-card" id="route-policies" tabIndex={-1}>
                    <div class="auto-card-head">
                      <h2>Policies</h2>
                      <button
                        class="btn"
                        onClick={() =>
                          edit((r) =>
                            r.policies.push({ name: '', groups: [], accounts: [], useAuto: false, requireQuota: true }),
                          )
                        }
                      >
                        Add policy
                      </button>
                    </div>
                    <p class="aside">Allow individual accounts, groups, or both. An empty policy blocks every login.</p>
                    <Index each={rules().policies}>
                      {(p, i) => (
                        <div class="route-edit">
                          <div class="route-row">
                            <input
                              aria-label="Policy name"
                              placeholder="Policy name"
                              value={p().name}
                              onChange={(e) => renameInput('policies', i, e.currentTarget)}
                            />
                            <button
                              class="linkish"
                              disabled={!!p().name && [...rules().projects, ...rules().aliases].some((m) => m.policy === p().name)}
                              onClick={() => edit((r) => r.policies.splice(i, 1))}
                            >
                              Remove
                            </button>
                          </div>
                          <div class="chips">
                            <For each={rules().groups}>
                              {(g) => (
                                <button
                                  class="chip"
                                  disabled={!g.name}
                                  aria-pressed={p().groups.includes(g.name)}
                                  onClick={() => edit((r) => toggle(r.policies[i].groups, g.name))}
                                >
                                  Group · {g.name}
                                </button>
                              )}
                            </For>
                          </div>
                          <Accounts group={p()} toggle={(id) => edit((r) => toggle(r.policies[i].accounts, id))} />
                          <label>
                            <input
                              type="checkbox"
                              checked={p().useAuto}
                              onChange={(e) => setDraft('rules', 'policies', i, 'useAuto', e.currentTarget.checked)}
                            />{' '}
                            Use auto mode order, schedules and ceilings
                          </label>
                          <label>
                            <input
                              type="checkbox"
                              disabled={p().useAuto}
                              checked={p().useAuto || p().requireQuota}
                              onChange={(e) =>
                                setDraft('rules', 'policies', i, 'requireQuota', e.currentTarget.checked)
                              }
                            />{' '}
                            Require fresh quota data
                          </label>
                          <span class="aside">
                            Projects ·{' '}
                            {rules()
                              .projects.filter((m) => m.policy === p().name)
                              .map((m) => m.pattern)
                              .join(', ') || 'None'}
                          </span>
                        </div>
                      )}
                    </Index>
                  </div>
                  <div class="auto-card" id="route-projects" tabIndex={-1}>
                    <div class="auto-card-head">
                      <h2>Project rules</h2>
                      <button
                        class="btn"
                        onClick={() =>
                          edit((r) =>
                            r.projects.push({ kind: 'directory', pattern: '', policy: policy(), exception: false }),
                          )
                        }
                      >
                        Add project
                      </button>
                    </div>
                    <p class="aside">
                      New Remuda launches must satisfy every matching policy. Global logins stay unchanged.
                    </p>
                    <Index each={rules().projects}>
                      {(m, i) => (
                        <div class="route-edit">
                          <div class="route-row">
                            <select
                              aria-label="Rule type"
                              value={m().kind}
                              onChange={(e) => setDraft('rules', 'projects', i, 'kind', e.currentTarget.value)}
                            >
                              <option value="directory">Directory tree</option>
                              <option value="namespace">Git namespace</option>
                              <option value="repository">Exact repository</option>
                            </select>
                            <PolicyPicker
                              value={m().policy}
                              change={(v) => setDraft('rules', 'projects', i, 'policy', v)}
                            />
                            <button class="linkish" onClick={() => edit((r) => r.projects.splice(i, 1))}>
                              Remove
                            </button>
                          </div>
                          <input
                            aria-label="Project pattern"
                            placeholder={
                              m().kind === 'directory'
                                ? '/home/me/work'
                                : m().kind === 'namespace'
                                  ? 'github.com/team'
                                  : 'github.com/team/project'
                            }
                            value={m().pattern}
                            onInput={(e) => setDraft('rules', 'projects', i, 'pattern', e.currentTarget.value)}
                          />
                          <label>
                            <input
                              type="checkbox"
                              checked={m().exception}
                              onChange={(e) => setDraft('rules', 'projects', i, 'exception', e.currentTarget.checked)}
                            />{' '}
                            Replace broader rules for this {m().kind === 'directory' ? 'path' : 'remote'}
                          </label>
                        </div>
                      )}
                    </Index>
                    <label>
                      Unmatched projects{' '}
                      <select
                        value={rules().unmatched}
                        onChange={(e) => setDraft('rules', 'unmatched', e.currentTarget.value as Rules['unmatched'])}
                      >
                        <option value="deny">Refuse (strict)</option>
                        <option value="unmanaged">Use pins or global login</option>
                      </select>
                    </label>
                  </div>
                </Show>
              </div>
              <Show when={tab() === 'Projects'} fallback={<ScopedKey />}>
                <Preview />
              </Show>
            </div>
            <Show when={dirty() || saved()?.pending}>
              <div class="savebar">
                <span>{saved()?.pending ? 'Finish routing setup' : 'Unsaved routing changes'}</span>
                <button class="btn" disabled={busy()} onClick={() => fetchRules()}>
                  Revert
                </button>
                <button class="btn go" disabled={busy()} onClick={() => fetchRules(true)}>
                  Save routing
                </button>
              </div>
            </Show>
          </Show>
        }
      >
        <p class="note">
          Enabling auto mode switches the global login. Policies can reuse the order and schedules even when global
          switching is off.
        </p>
        <select aria-label="Global provider" value={global()} onChange={(e) => setGlobal(e.currentTarget.value)}>
          <For each={store.s!.providers}>{(p) => <option value={p.id}>{p.name}</option>}</For>
        </select>
        <AutoMode providers={store.s!.providers.filter((p) => p.id === global())} />
      </Show>
    </div>
  );
}
