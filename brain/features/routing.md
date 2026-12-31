# Routing

Routing is local to one Remuda store. Use **Routing** on the authenticated
page to choose who can run a project and who can answer requests to an API
alias. No repository file or shared login name is needed. The first save
activates the project rules, including when setting up only an API alias.
The initial choice for unmatched projects is **Refuse (strict)**. Choose
**Use pins or global login** explicitly on a proxy host that also needs
unmanaged launches.

The binary owns policy evaluation. It uses `remuda-core` for identity
checks and session lifetime and implements the host callbacks of
`remuda-proxy` for inference. Neither library reads project rules.

## Permissions and selection

1. A group holds accounts from any providers. A policy allows its individual
   accounts followed by its groups, in selection order. An empty policy
   allows nobody. A grant is the provider plus the SHA-256 of the store
   account ID. For Claude that ID includes the organization, for Codex the
   seat within the workspace. A rename keeps a grant. A different account
   using the same login name or a replacement API key needs a new grant.
2. Every applicable policy must allow the same account. The first matching
   policy supplies the order. The resolver filters by provider, identity,
   sidecar verification and any requested name before ranking. A missing or
   mismatched credential digest excludes a login. At use, Remuda checks
   the actual credentials again through the provider. Codex requires a seat
   claim and a workspace matching the access token, without competing API
   credentials. These are local token checks. The upstream authenticates them.
3. New policies require fresh named TokenGauge readings. A snapshot over
   30 minutes old, one from before the last switch, a stale reading, or
   exhausted windows cannot authorize fallback. A named reading must also
   be at least as recent as the login's capture and last credential file
   change. This prevents a reused name from inheriting old quota. A rename,
   restore or token rewrite can require a new reading. Turning off that requirement
   allows policy order when the provider has no figures at all. It does
   not waive an existing stale reading. If any policy requires quota, it
   applies to the whole selection.
4. Any policy can opt into the provider's saved auto mode order, schedules,
   ceilings, reservations, tiers and balancing. This also requires quota.
   Eligibility filters each tier before scoring. There is no current login
   to prefer, no dwell time and no forced fallback. The global switch can
   stay off. Turning it on still changes the global login independently.

The CLI and page preview use the same decision as a launch. They read saved
metadata, pins, config and the quota snapshot. They do not sync, contact a
provider, refresh or launch. The page can preview an unsaved draft. Each matching
project rule appears beside its policy. The section links show counts
from the draft and let you jump back to the rules or policies. An
actual launch may still fail if a credential has changed, expired or cannot
be confirmed. The private page shows excluded names and reasons. A proxy
client gets a short refusal.

## Matching a project

Use an existing absolute directory, a Git namespace such as
`github.com/example`, or an exact repository such as
`github.com/example/widget`. Directory trees use canonical path components.
A linked worktree also matches the main checkout when its common directory
is that checkout's `.git`. Nested checkouts retain their ancestors' matches.

All local fetch and push URLs count, including forks. HTTPS, SSH and scp-style URLs
match across clones. User information, default HTTP(S) and SSH ports,
trailing slashes and a single repository suffix `.git` drop out. Namespace
names retain `.git`. For a repository whose name itself ends in `.git`,
use the clone URL spelling with `.git.git`. Hosts and GitHub paths fold
case. Other paths preserve it. Remuda runs `/usr/bin/git config` on specific
bounded regular files with an empty environment and includes disabled.
Includes and unsupported addresses refuse remote resolution. It does not
run hooks, contact a remote or follow Git's global URL rewrites.

Within one path or one remote, broader rules apply first. A checked
**Replace broader rules** drops earlier matches for that path or remote
only. Exact repositories come after namespaces. Independent paths and
remotes still intersect. Duplicate patterns, missing references and moved
directory rules invalidate the ruleset, including for unrelated projects,
until repaired. Conflicting grants leave no eligible account.

Git metadata can be changed by whoever controls a checkout. For work,
protect the parent directory and keep strict mode on. A remote is a way
to find a mapping, never proof of a repository's origin. A repository-only
preview omits local paths and pins.

```sh
remuda route claude ~/src/work/widget
remuda route codex --repository github.com/example/widget
remuda route claude ~/src/work/widget --login team
```

To migrate a pin, run `remuda pin` in its directory, put the intended
accounts in a policy, add the mapping, preview and save. An explicit login
takes precedence over a trusted pin. Either must pass the policy. Remove
your own obsolete pin with `remuda pin --remove claude` if desired, then
preview again. Leave shared files alone.

## Launch boundaries

`remuda run`, the provider shorthand and the optional shims use the same
launch path. `remuda shims` creates private links and prints the directory
to put first on PATH. `remuda shims --remove` removes only links to this
executable. Neither command edits a shell or dispatcher. Before routing is enabled,
Omarchy can still dispatch a launch with the shim removed from its PATH
to prevent recursion. Once configured, even unmatched launches skip the
Omarchy agent-accounts dispatcher and relative PATH entries. This keeps
the shim on PATH for a nested launch into a protected project. Remuda
passes the absolute store directory to the child. Use trusted executable
directories and keep the real CLI on PATH after the dispatchers.

Codex `-C` and `--cd` and Grok `--cwd` are consumed once and the child starts
in that directory. Multiple choices are refused. Managed launches reject known
resume, background, extra-directory, worktree and auth/config overrides, clear known
provider auth and endpoint variables, and request file-based Codex auth
or disable Claude settings sources. Grok 1.0.116 also takes `--load`,
`--workspace`, `--force-login` and `--header` without listing them in its
help, and those are refused too (`launch::moves_grok`). Grok has no option that sets its settings
aside, so a managed launch reads `config.toml`, `managed_config.toml` and
`requirements.toml` in `GROK_HOME` and `/etc/grok` and refuses to start when
one sets a model's own key or URL, a credential helper, another identity
provider or endpoint, or patches that could (`launch::check_grok`): Grok puts
those before the login. Nested invocations reaching a shim
resolve again. Starting a real binary directly, changing directory inside
a session, another user's service, or arbitrary programs running as the same
OS user are outside this boundary. Settings, history and tools can remain
shared. A proxy alone cannot infer a working directory or intercept native
calls sent elsewhere.

Managed launches always use a [session directory](run.md). An inactive
login retains the usual session lease, refresh, attribution and recovery
rules. When the selected login is globally active, its CLI keeps ownership
of renewal. The isolated copy has no refresh token and must start
with at least five minutes of access remaining. Close its terminals and
relaunch at expiry. Recovery recognizes the `.access-only` marker, never
syncs that stripped copy back and sets aside any new renewable login found
there. A global switch cannot replace the copy in the running session.

## Scoped requests

Under **API aliases**, save an alias such as `ocr`, its policy and up to
16 explicit `provider/model` targets in fallback order. An alias marked
passthrough has no targets: its name is the model, sent to the provider its
prefix names (`claude-*` Claude, `gpt-*` Codex...), and saving refuses a
name no prefix routes. Issue a scoped key for one or more aliases with a
second policy representing the trusted client, and optionally name one of
them its fallback. Under **API proxy**, verify the selected key's name,
aliases and policy before copying its value or shell exports. Revoking the
selected key clears the copy controls until you select another key. Revoke
a referencing key before removing or renaming its policy or any of its
aliases. Keep unrestricted keys separate.

The [sign-in status endpoint](proxy.md) shows a verified account when at
least one permitted alias targets its provider with a supported model and
both policies include the same account identity. An expired token still
appears. A replacement account under the same name needs its own grant.
The status check reads stored credentials without contacting providers.
If a listed credential or its sidecar is missing or unreadable, the endpoint
returns HTTP 503. The store skips individual directory entries it cannot
read while listing names, so a successful response can omit a login.

A scope with one alias and no fallback is stored as `alias`, the spelling
0.49 reads. Any other scope is stored with `aliases` or `fallback`, which
0.49 refuses with the whole settings file: after a downgrade every key is
refused rather than one key widened.

The key is the client boundary. Its model list contains only its aliases.
A request for a model it does not list goes to its fallback, or is refused
when it has none.
Raw models, alternate routing fields and caller-supplied project claims
cannot expand it. Before each attempt the listener rechecks the key,
alias, both policies, quota, session leases and cooldowns under the store
lock. It skips expired stored logins before ranking. It then releases the
lock to confirm the chosen identity with the provider. Before forwarding,
it repeats selection under the lock and requires the same credential and
route. A scoped request never syncs, repairs or refreshes stored logins.
If the global CLI renewed its login, run `remuda ls` to sync it.
The local request journal records the actual target and login per attempt
except for token counts.

Only HTTP 429 or 503 before writing a response can advance to another
listed target. Cooldown applies to the account and target, using numeric
Retry-After seconds (1 to 86400, default 60). When fallback runs out, the
client receives the final temporary status and any numeric `Retry-After`.
Authentication errors,
transport failures and partial streams stop. No paid route is added
automatically. An optional opaque `X-Remuda-Review` hint prefers a previous
successful account and model for an hour while eligible. It is scoped
to a key and routing revision, held in memory with up to 1024 entries,
and confers no permissions. Restarts clear cooldowns and preferences.

## Open Code Review and remaining limits

Keep the native review engine. Give only a trusted job its own scoped key
and the proxy endpoint, and request the alias. Keep untrusted PR code,
scripts, dependencies and workflow changes away from secrets and the
runner's credential directory. Use loopback or protected transport. The
proxy speaks plain HTTP.

[OCR's action](https://github.com/alibaba/open-code-review/blob/v1.14.2/action.yml)
fingerprints the configured model and extra headers. Changing the backend
behind a stable alias is invisible to that checkpoint. Force a full review
or bump a stable, nonsecret revision in `llm_extra_headers` when changing
the review model. A different per-run ID there invalidates reuse too.

Protocol translation does not establish provider authorization.
[OCR's ChatGPT preview](https://github.com/alibaba/open-code-review/blob/main/pages/src/content/docs/en/chatgpt-preview.md)
excludes shared CI using personal credentials. Check
[Claude's terms for authentication](https://code.claude.com/docs/en/legal-and-compliance)
and [Codex authentication guidance](https://developers.openai.com/codex/auth/)
before deployment. Use only credentials authorized for that client and
workload. An alias cannot make a provider without a supported upstream work.

A live Codex CLI 0.177.3 check used an access-only session with
`--no-daemon exec --ephemeral`. Claude Code 2.1.346 accepted an access-only
session against a local test endpoint. OCR 1.14.12 completed a native review
against a local test provider after the first alias target returned 429.
Grok 1.0.116 ran a session on a synthetic login against a local endpoint, with
every request on the session's account.
These checks cover the tested clients and protocols. Verify provider
authorization and behavior separately before using a CI runner.

New CLI flags, safe resume across projects, hybrid routing of native
traffic and durable review affinity remain open. No policy follows a machine
export. Configure each host before using it for protected work.

[Proxy mesh](proxy.md#proxy-mesh) leaves scoped clients on this machine.
Its optional quota check uses [the same freshness rules](../../src/routing/mod.rs)
for the identified active login and ignores past resets. It uses
[auto mode’s window selection](../../src/auto.rs), so extra limits count
only when there are no account windows. A missing reading does not establish exhaustion. See the
[preflight tests](../../src/serve/mesh/tests.rs).

## Sources

- [src/routing/mod.rs](../../src/routing/mod.rs), [project.rs](../../src/routing/project.rs), [launch.rs](../../src/routing/launch.rs)
- [src/main.rs](../../src/main.rs), [shims.rs](../../src/shims.rs), [session.rs](../../crates/remuda-core/src/session.rs)
- [src/proxy/scoped.rs](../../src/proxy/scoped.rs), [forward.rs](../../crates/remuda-proxy/src/forward.rs), [settings.rs](../../src/proxy/settings.rs)
- [src/serve.rs](../../src/serve.rs), [Routing.tsx](../../web/src/components/Routing.tsx)
- [Draft editing tests](../../web/src/routing.test.ts) and [credential listing](../../crates/remuda-core/src/store.rs)
- [Visibility checks](../../src/proxy/scoped.rs) and [proxy status tests](../../src/serve.rs) `proxy_login_status_exposes_only_permitted_names_and_deadlines`
