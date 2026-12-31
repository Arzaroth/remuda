# The store

## Location

`$REMUDA_STORE`, else `$XDG_DATA_HOME/remuda/credentials`, else
`~/.local/share/remuda/credentials` ([paths.rs](../../crates/remuda-core/src/paths.rs)
`store_root`).

A [same-account sign-in](../features/sign-in.md) writes the stored entry
before updating a matching live login. If installation fails, a set-aside
copy survives a subsequent sync of the old live login. Codex also records
the outgoing and replacement pair before saving, so an equal or earlier
expiry cannot make sync overwrite the replacement with the old tokens.
A retry can fail on either side of the credential write. The private marker
keeps the digest of the still-pending pair alongside the new one, separated
by a newline. Another retry retains only the pair that still matches the
live and stored files. See [DEC-20261226-9abf2a](../decisions/DEC-20261226-9abf2a-codex-pending-retry.md).

## Layout

```
<store>/.routing-pending          first activation in progress, launches blocked
<store>/.routing-enabled          opt-in marker retained if the rules directory is lost
<store>/.routing/rules.json       local permissions and mappings, never exported
<store>/.shims/{claude,codex,grok} optional links to remuda
<store>/.lock
<store>/.proxy-tls/<id>/          generated cert.pem and private key.pem
<store>/.mesh.json                private peer keys, pins, order and incoming grants
<store>/.watch.json               private proxy keys, optional pins, last results and remote reminders
<store>/.watch.lock               serializes watch changes separately from credential operations
<store>/.sign-in-notices.json     last delivered desktop warning and capture time per login
<store>/.sign-in-notices.lock     serializes local delivery after the store lock is released
<store>/.rejected-<provider>-<seat digest>.json   last refused refresh token digest and capture time
<store>/.remote.json              remote access settings: described in web.md
<store>/.remote-auth.json         password hash and session hashes, under .remote-auth.lock, never exported
<store>/.codex-recovery-<seat digest>.json   last early attempt or confirmed recovery
<store>/.codex-install-<seat digest>         pending sign-in or early renewal installation
<store>/claude/<name>.json        {"claudeAiOauth": {...}}, the login only
<store>/claude/<name>.meta.json
<store>/codex/<name>.json         auth.json, whole
<store>/codex/<name>.meta.json
<store>/grok/<name>.json          auth.json, whole
<store>/kimi/<name>.json          credentials/kimi-code.json, whole
<store>/cursor/<name>.json        cursor-agent's auth.json, whole
<store>/antigravity/<name>.json   agy's token file, whole
<store>/glm/<name>.json           {"key": ...}
<store>/opencode/<name>.json      {"key": ...}
<store>/deepseek/<name>.json      {"key": ...}
<store>/minimax/<name>.json       {"key": ..., "region": "global" | "cn"}
<store>/openrouter/<name>.json    {"key": ..., "management": ...}, management optional
<store>/copilot/<name>.json       {"key": ...}, a GitHub token
<store>/<cli>/<name>.meta.json
<store>/<cli>/.set-aside-<account>-<ms>.json   tokens no login holds: see "Set aside"
<store>/.received-<ms>.json       a bundle received over a wormhole that restore stopped on with an error, or whose tokens it could neither store nor set aside
```

A credential file has the shape of the CLI's own file, so a reader that parses
the CLI's file parses the stored one unchanged. An API key's is `{"key"}` plus
what its sign-in asked for: MiniMax's `region` (which host the key answers on;
a file without it reads as `global`) and OpenRouter's optional `management`
key, which a switch never writes anywhere. Both are part of the TokenGauge
contract below, for its readers of those providers. Claude's holds only
`claudeAiOauth`: `mcpOAuth` stays in the live file, shared.

The sidecar (`inferfolio::credentials::Meta`, re-exported as `store::Meta`, camelCase): `accountId`, `email`, `capturedAt`
(ms), optional `label`, `credsDigest`, and for Claude `oauthAccount`, the block restored into
`.claude.json` on a switch, whose tiers say which Team seat a login holds
([team seats](../features/team-seats.md)). `accountId` is Claude's `accountUuid` and
`organizationUuid` joined with `__` (`inferfolio::accounts::claude`; a sidecar
written before that keeps the bare `accountUuid` until `Store::get` reads it
under the joined id and `ops::heal`'s `Store::rekey` writes that into it), and for
Codex the seat (`chatgpt_account_user_id`), not the workspace id in
`auth.json`. For Grok it is the access token's `sub`, for Kimi the `user_id`
kimi.com's `/me` answers, for Cursor the user id in the token's `sub`, for
Antigravity the Google address in lower case, and for an API key `key-` and the first 16 hex digits of the key's SHA-256
(`inferfolio::accounts::api_key`). Both applications use
`inferfolio::credentials` to enumerate login names and compute sidecar digests.

Files starting with `.` are never credentials. A credential that cannot be
read (no sidecar, bad JSON) is skipped with a warning rather than failing the
listing. When a refresh answers for another account than the sidecar's, the
server has already rotated the token, so the result is kept in a
`.set-aside-...` file and named in the error rather than dropped.

## Names

Letters, digits, `-`, `_`, `.`; not starting with `.`, not ending in `.meta`
(`store::validate_name`), so a name can neither escape the directory nor shadow
a sidecar.

## Writes and the lock

Every write goes through `fsx::write_private`: a sibling temp file, fsync,
rename, mode 0600 (or the target's existing mode). A symlinked target is
written where the link points, so the link survives. Directories are created
0700.

A credential and its sidecar are two renames, so the sidecar records
`credsDigest`: the SHA-256 of the credential file's exact bytes, as 64
lowercase hex characters. The credential is written first, so a crash in
between leaves a sidecar whose digest does not match. The one exception is a
sidecar with no digest (written by 0.1.0), which would pass for anything: it
is replaced first. A sidecar that is not JSON is written over like one with
a digest, the credential first. `Store::put_files` writes in the same order, and gives a
sidecar it is handed without a digest the digest of the bytes it stores.
`Store::get` marks a mismatched entry unverified, and
`ops::heal` runs at the start of every sync, the CLI signed in or not: it asks
the provider whose tokens the entry holds, refreshing them first if the access
token has expired, and rewrites the sidecar. When the refresh names no account
and the provider still cannot say whose the new tokens are, they are kept in a
`.set-aside-...` file and the entry stays unverified. It never refreshes an entry holding the CLI's live login, which would
sign the CLI out; `refresh` renews that one only through `ops::refresh_active_with_recovery`, which writes the CLI's files too. Until an entry is identified it is not refreshed, switched
to, labelled or matched by account, `ls` marks it `[unverified]` and the page
disables it; if it holds the live login, that login is reported as the
unconfirmed active one, so nothing overwrites it without `--discard`. A digest
missing from a sidecar is trusted. `rename` moves the sidecar first and undoes
that if the credential cannot follow.

`<store>/.dirs.json` records where the last interactive command found each
CLI's login; see [distribution.md](distribution.md). `<store>/.last-refresh.json`
records the last scheduled refresh for the page; see
[../features/refresh.md](../features/refresh.md). `<store>/.proxy.json` holds
the proxy's keys, port and HTTP settings. The private
`.proxy.local.json` keeps TLS paths, the HTTPS LAN switch, public URL and
digests of key registrations opted into renewal. A key must still exist and
match its ID, creation time, secret and scope. See [proxy.md](proxy.md)
and [the rollback test](../../src/proxy/settings.rs)
`older_proxy_edits_keep_tls_without_restoring_revoked_or_rotated_keys`.
Generated certificates and keys stay on this machine. Replacing or disabling
a certificate leaves earlier files in their private directories. For pinned
watches, [the saved key](../../src/watch.rs) is an object containing the secret
and fingerprint. A 0.56.0 reader refuses that watch file instead of silently
dropping the pin. Remove pinned watches before downgrading. Standard watches
keep the string key. See [the certificate permission test](../../tests/cli.rs)
`proxy_https_generates_private_files_and_requires_explicit_rotation`.

`<store>/.last-switch.json`
records when each provider was last switched; see
[../features/switching.md](../features/switching.md). None is under a
provider directory, and all are dot-files, so none is a credential to
TokenGauge. They are written through `fsx::write_record`, best effort.
`<store>/.browser/<cli>/<name>/` is a login's own browser profile, made when a
sign-in opens with `window = "profile"`; it holds that account's web session,
so it is 0700 and goes with the login on `rename` and `rm`; see
[../features/sign-in.md](../features/sign-in.md#where-it-opens).
`<store>/.runs/<cli>/<name>/` holds a `remuda run` session's directory and
lock while it runs, and `<store>/.pins.json` the `.remuda.toml` files allowed;
see [../features/run.md](../features/run.md).
`<store>/.artifacts.json` records which account published each Claude Code
artifact and which files a session published. See
[../features/artifact-hook.md](../features/artifact-hook.md).
`<store>/.log.jsonl` (and `.log.1.jsonl` once it rotates) is the log, appended
to under `<store>/.log.lock`. The same lock guards `<store>/.usage-resets.json`,
which keeps confirmed Claude resets for Value across log rotations. See
[../features/log.md](../features/log.md).
`<store>/.attribution.jsonl` is the ledger of which login each CLI spent and
when, appended to under `<store>/.attribution.lock`; its format belongs to
`inferfolio::usage::ledger`, and TokenGauge reads it (below).
`<store>/.proxy-requests.jsonl` (and `.proxy-requests.1.jsonl` once it
rotates) is the proxy's request log, appended to under
`<store>/.proxy-requests.lock`; see [../features/proxy.md](../features/proxy.md#the-request-log).

`Store::lock` takes an exclusive `flock` on `<store>/.lock`, released when the
process exits, so a crashed command never leaves the store locked.

## The TokenGauge contract

TokenGauge's ADR 0003 reads this store to draw one meter per credential and
never writes it. What it relies on: the paths above, the file shapes, and the
sidecar keys `accountId`, `email`, `label`, `credsDigest` (how it is
computed included), and `oauthAccount`'s `seatTier` and
`userRateLimitTier`. A change to any of those is a
change to that ADR as well.

TokenGauge also reads `.attribution.jsonl` to give each billed request a
login. Its lines are declared in Inferfolio (`usage::ledger`), not here, so
the writer and the reader share one definition: `live` lines (from when a CLI's
files hold a login) and `run` lines (a Claude Code or Grok session a
`remuda run` spent).
It reads `.proxy-requests.jsonl` the same way (`usage::requests`).

For [early Codex renewal](../features/refresh.md#early-codex-recovery),
TokenGauge alone writes `tokengauge-codex-401.json` beside its configured
snapshot. Remuda reads that file locally and keeps its own private budget
under the store lock, outside the provider directories. The budget filename
uses the SHA-256 digest of the seat ID so a rename preserves the limit.
It holds a single timestamp marked `Spent` or `Recovered`. Remuda flushes
the file and its directory before spending a grant. If the rotated access
token has no later expiry, a private installation marker holds a SHA-256
digest of the outgoing and rotated credentials in that order. When sync
finds this exact pair, it keeps the replacement whichever side holds it.
If only the CLI received the replacement, sync repairs the named credential
even if the spent token expires later. A successful save and installation
clear the marker. These local files stay outside credential bundles and the page.

## Routing

The [routing editor](../features/routing.md) writes private JSON atomically
under the store lock. The version is the SHA-256 digest of the compact JSON
rules. It prevents stale saves and detects accidental edits, including a
missing mapping in an otherwise valid document. The version and rules are
written together. Edit through the page and restore a damaged file from a
trusted backup.

On first save, the editor creates `.routing-pending` before writing any
rules and renames it to `.routing-enabled` to activate them. If interrupted,
the editor can retry setup while launches stay blocked. After activation,
a remaining marker or rules directory with missing rules makes a launch
fail closed. The trust boundary is the local store. Replacing the whole
store or pointing Remuda at a different one also changes the policies.
The credential and sidecar formats read by TokenGauge are unchanged.

## Planned resets

Remuda alone writes `.planned-resets.json` at the store root. TokenGauge
reads it when the two programs use the same store. The [format and
expiry rule](../decisions/DEC-20261226-017c90-planned-resets.md) keep plans
independent of credential files, historical readings and redemption logs.
A reported opening takes precedence over a start inferred from the
deadline. For a window that has already closed, the [snapshot reader](../../src/gauge.rs)
keeps the opening separately as `elapsedOpenedAt` for reset confirmation.
The window still has zero usage and no active deadline.
A missing login or a reading with no matching window leaves a
provider-wide plan visible for cancellation until confirmation or expiry.
Both Quota and `remuda reset list` can confirm a plan from an unnamed
window for the verified active login. After a switch, the snapshot and
the provider's sample time, when present, must both be at least as recent
as the switch. Listing plans leaves the plan file unchanged.
See the [partial snapshot tests](../../src/serve.rs), [CLI tests](../../tests/cli.rs)
and [opening tests](../../src/planned.rs).

[Mesh settings](../../src/serve/mesh.rs) are machine-local and excluded from
exports. Saving checks the version again under the store lock. Incoming
permissions bind the key’s registration including its scope. The same lock
protects the final check of the registration and sign-in flag. Replacing a
key invalidates that grant. See the [mesh tests](../../src/serve/mesh/tests.rs).

## Sources

- [src/planned.rs](../../src/planned.rs) and [tests/cli.rs](../../tests/cli.rs)

- [crates/remuda-core/src/store.rs](../../crates/remuda-core/src/store.rs)
- [Pending installation and sync](../../crates/remuda-core/src/ops.rs) `pending_rotation`, `renew_active`
- [LoginTarget and guarded installation](../../crates/remuda-core/src/capture.rs) `failed_sign_in_retry_preserves_the_pending_codex_installation`, [sign-in tests](../../src/commands.rs)
- [Early recovery and budget tests](../../src/recovery.rs)
- [Scheduled rotation tests](../../tests/cli.rs)
- [Shim links](../../src/shims.rs) `CLIS`, and [tests/cli.rs](../../tests/cli.rs) `a_routed_grok_starts_in_the_project_on_a_copy_that_cannot_renew`
- [Run lines](../../crates/remuda-core/src/attribution.rs) `RunWatch`, and [tests/cli.rs](../../tests/cli.rs) `a_grok_session_and_a_nested_remuda_each_see_their_own_login`
- [crates/remuda-core/src/fsx.rs](../../crates/remuda-core/src/fsx.rs)
- [crates/remuda-core/src/paths.rs](../../crates/remuda-core/src/paths.rs)
- [Reminder selection and delivery tests](../../src/notify.rs), [timer test](../../tests/cli.rs) `scheduled_sign_in_notifications_do_not_need_the_page_or_tokengauge`
- [Watched sign-in](../../src/watch/login.rs) binds a pending attempt to the saved endpoint, key and optional fingerprint. The desktop saves only the refreshed watch status. The cached renewal permission guides the next notification.
- [Watch settings and reminders](../../src/watch.rs), [CLI tests](../../tests/cli.rs) and [page redaction test](../../src/serve.rs) `watched_logins_are_local_and_never_include_keys`
