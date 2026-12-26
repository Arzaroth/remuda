# Token refresh

Access tokens live hours (Claude) to days (Codex). A stored credential nobody
refreshes goes stale, and Claude's refresh token eventually expires too, so
anything reading the store (TokenGauge) needs the inactive ones kept fresh.

`remuda refresh [name] [--force] [--within MIN]` refreshes every inactive
credential whose access token expires within `MIN` minutes (default 60), or
has no known expiry. `--force` refreshes regardless; a name narrows it to one.
The CLI normally owns an active credential while its access token is fresh
or only just expired. [Repeated Codex rejection](#early-codex-recovery)
can trigger an early renewal. See
[the active login](#the-active-login) for when remuda renews it. So is a login a `remuda run` session holds, whose CLI owns it in
turn ([run.md](run.md)). An API key (GLM, opencode Go) never expires and is never refreshed. A CLI whose live login cannot be read is skipped whole, since which of
its credentials is active is unknown. A refresh that answers for a different
account than the sidecar's is refused and not saved, and the tokens it rotated
are kept in a `.set-aside-...` file named in the error. A refused refresh token
says to sign that credential in again. Failures are listed per credential and
the command exits non-zero.

A refreshed Claude credential then has its profile read again
(`Provider::replan`): `subscriptionType` and `rateLimitTier` beside the
tokens, and the sidecar's `oauthAccount` laid over the one kept. Claude Code
writes the plan at sign-in and never lowers it, so without this a lapsed
subscription would keep its old plan in `ls`, on the page and in TokenGauge.
An account with no plan has a null `subscriptionType` and the
`default_claude_ai` tier, which lists as `free`. A profile that cannot be read
leaves the plan as it was and only warns, since the rotated tokens must be
saved; one that names another account is refused like a refresh that does.

A credential whose sidecar does not match it (`[unverified]` in `ls`) is not
refreshed until it has been identified again.

`remuda-refresh.timer`, installed by `install.sh`, runs `remuda refresh
--scheduled` every 30 minutes. `--scheduled`, or any run as a remuda unit, first
checks each CLI's directory against the store's record of where the last
interactive command found it, and skips a CLI where they differ or there is
no record; naming a credential of a skipped CLI says so (see
[distribution.md](../architecture/distribution.md)).

`commands::refresh` prints each line as it goes and also fills a `Report`:
the credentials it refreshed, and a line per problem. When any credential
failed it returns `commands::Failed`. A scheduled run then writes
`<store>/.last-refresh.json` (`runs::record`, built by `runs::Run::of`): when
it ran, what it refreshed, and as problems the CLIs it skipped, the report's
lines and any other error that ended the run (an unreadable store, a CLI that
could not be synced), but not `Failed` itself, which only counts them. The
page's health line reads it. Only a run with no store at all records nothing.
Interactive runs record nothing.

After recording the run, Remuda releases the store lock and takes the
reminder lock. It then reads a fresh snapshot under the store lock and
holds the reminder lock through delivery. This prevents delayed runs from
erasing newer deliveries. Remuda checks stored logins for every provider
whose directories matched, including on a failed refresh. It releases the
store lock before asking `notify-send` on Linux or Notification Center on
macOS to show the login and sign-in command. An unavailable desktop leaves
the reminder due for the next run. The helper has three seconds to answer.

The most urgent due reminder wins, at seven days, three days, 24 hours or
when sign-in is required. An explicit refusal needs no known deadline.
A private record tracks the last delivered warning per qualified login and
capture time. A new sign-in starts a fresh sequence. A healthy login drops
out of the record. Skipped providers keep their previous reminders.
See [DEC-20261226-8b809d](../decisions/DEC-20261226-8b809d-sign-in-notifications.md).

## Watched machines

On a new monitoring desktop, interactive `remuda watch` writes the directory
record before checking watches. This starts the private store needed by
`serve` without a local login. The timer still refuses a missing store.

For a [self-signed certificate](proxy.md#self-signed-certificates), copy the
pairing details from the server through a trusted channel. Supply the entire
`https://host:port#sha256=…` string as the URL, or use `--fingerprint` with
the 64 hexadecimal digits separately. The desktop checks the leaf, host
and dates before sending a key. On rotation, verify the new fingerprint,
remove the old watch and add it again. The local Status page supports both
operations. Standard HTTPS watches keep system trust.

`remuda watch add URL [--name NAME]` reads a proxy key with terminal echo
off or from stdin. With no URL, it asks before using an Anthropic or OpenAI
environment pair with a Remuda key. It checks the proxy before saving and
accepts HTTPS, plus HTTP on a numeric loopback address. An IPv6 host
gets the prefix `ipv6-` with colons converted to hyphens. Each request has
an eight-second deadline and refuses redirects. `remuda watch` checks all
machines. `remuda watch remove NAME` forgets one. Reminders include
`login --on` when allowed, otherwise the command to run on the server.
Every successful check clears reminders for resolved problems, including
manual checks between timer runs. After a successful sign-in the
[desktop](../../src/watch/login.rs) checks that machine again.

After local reminders, the timer checks each machine's proxy status using
its key. No local login or running page is needed. A failure hides the
old login list, keeps the time of the last success and never prevents
checking other machines. An outage lasting a day triggers one desktop
alert until a successful check. Login reminders use the same thresholds
as local alerts. See [DEC-20261226-15eb25](../decisions/DEC-20261226-15eb25-watch-logins.md).

## TokenGauge usage

When the report lists anything refreshed, the command asks TokenGauge's daemon
to fetch at once (`gauge::nudge`), so a login it skipped as expired gets its
figures back without waiting for its next poll. A run that refreshed nothing,
such as most timer runs, leaves TokenGauge alone. The page's refresh always
asks, since someone is looking at it.

## When to sign in

`ops::needs_sign_in` checks the provider deadline and any explicit refusal
for this provider, account, capture time and refresh token. A successful
grant clears that private marker. A rotation or sign-in invalidates it.
Transport and server failures leave it alone. The CLI and page warn in the
last seven days if the deadline is known. See [the regression tests](../../src/commands.rs)
and [decision](../decisions/DEC-20261226-1f1a38-sign-in-health.md).

## The active login

A CLI in use renews its login before the access token runs out, so a token
that has been expired for `[refresh] active_after` minutes (15 by default,
[config.md](../architecture/config.md)) most likely belongs to a CLI that was
closed or a machine that slept. It is a heuristic, not a proof: a CLI started
in the same moment would renew it too, and the write over the login read
below is what catches that. `refresh` then renews it in
place (`ops::refresh_active_with_recovery`), so the next start of the CLI does not have to,
and TokenGauge has figures for it meanwhile. Under the live lock it syncs the live login again and reads
the entry again, and only goes on when that login is still this credential,
confirmed (`synced: true`; one `identify` could not confirm is never
overwritten), its tokens in the CLI's files still that long expired, no
`remuda run` session holds it ([run.md](run.md)), and no session of a CLI that keeps its login in memory is open (Codex, through
`process::sessions_open`, as auto mode waits for). The new tokens are saved to the store first, then
written into the CLI's files with `Provider::install` over the login it read,
the way `use` installs one; a running CLI adopts the file change. When the CLI's
login moved in between, or the write fails, the tokens stay in the store and
the credential is listed as failed; the next run finds the store newer than
the CLI's expired login and installs it without refreshing again. When the
store write fails instead, the tokens are in the CLI's files and sync back;
when both fail they go to a `.set-aside-...` file. It prints `refreshed while active`.
`--force` does not reach the active login, and `[refresh] active = false`
leaves it to the CLI as before. The [proxy](proxy.md) uses zero grace for an expired access token on demand.
[Keep-warm](../decisions/DEC-20261218-e8c63f-keep-warm-spends-active-login.md) still never renews it.

## Early Codex recovery

A live OAuth usage request can receive HTTP 401 before the access token's
`exp`. The timer, interactive refresh and page refresh use the same
[exception](../decisions/DEC-20261220-e78c45-codex-early-rejection.md).
It applies only before known access-token expiry. An expired token still
waits out the normal expiry grace. Neither the ID token nor a quota error
message determines eligibility.

TokenGauge atomically publishes a [v1 record](../../tests/fixtures/tokengauge-codex-401.json)
beside its configured snapshot. The producer starts over on a token change,
another result, clock reversal or a gap over 30 minutes. Only the producer
sees intervening observations. Remuda checks the following under the store
and live locks.

- The active seat, credential digest and workspace are verified. The same
  session guards apply as for expiry.
- The v1 record must be a JSON object with exactly the four named fields.
  The regular file is private, owned by this user, has only one link,
  at most 1 KiB and in a user-owned directory others cannot write. Symlinks,
  missing files, unsupported versions and malformed records give no authority.
- `accessTokenSha256` matches the lowercase SHA-256 of the live access token's
  exact bytes. The two positive Unix millisecond timestamps must be distinct
  and ordered. The latest can be at most 30 minutes old and cannot be in
  the future. Their span must reach `active_after`. Time since the last
  observation does not count toward the grace.

Remuda [records one attempt per seat](../architecture/store.md#the-tokengauge-contract)
before the grant. It checks any pending rotation marker and rechecks the
live login and both session guards. If the marker is invalid, the login
changed or a session started, Remuda restores the prior budget and defers
recovery. A failed grant, a restart or an immediately rejected
replacement leaves that attempt spent. A new capture must postdate the attempt.
Otherwise a later run must find the rejection file absent and fresh, successful
quota for that named login, asked after both the attempt and the stored
credential change. A new rejection interval must begin after that reset.
A missing file alone cannot reset the limit. Neither can `--force`.

Installation uses the same compare-before-write as expiry. A concurrent CLI
write wins. Remuda keeps a saved rotation and a set-aside copy if that
installation fails. With matching evidence it can install the saved rotation
without another grant, even when both access tokens expire together. A
private marker ties that retry to the exact outgoing and stored logins.

A marker write failure after a grant cannot prevent saving the replacement.
If installation succeeds but saving the named credential fails, Remuda tries
to keep a separate copy and reports its location. On the next sync a matching
marker lets the live replacement repair the store even if it expires sooner.

The daemon nudge requests fresh readings.
Routing still applies its own identity, freshness and quota checks.

## Sources

- [Pinned verifier](../../src/watch/pin.rs) `matching_fingerprint_still_requires_the_right_host_and_dates` and [pairing test](../../src/serve.rs) `proxy_pairing_checks_the_leaf_before_saving_and_after_rotation`

- [src/commands.rs](../../src/commands.rs) `refresh`
- [crates/remuda-core/src/ops.rs](../../crates/remuda-core/src/ops.rs) `refresh_entry`, `refresh_active_with_recovery`
- [Evidence and budget tests](../../src/recovery.rs)
- [Quota confirmation and daemon nudge](../../src/gauge.rs)
- [Scheduled recovery tests](../../tests/cli.rs)
- [src/config.rs](../../src/config.rs) `Refresh`
- [crates/remuda-core/src/claude.rs](../../crates/remuda-core/src/claude.rs) `replan`, `apply_plan`
- [src/runs.rs](../../src/runs.rs)
- [systemd/remuda-refresh.timer](../../systemd/remuda-refresh.timer)
- [Reminder selection and delivery tests](../../src/notify.rs), [timer test](../../tests/cli.rs) `scheduled_sign_in_notifications_do_not_need_the_page_or_tokengauge`
- [Watch settings and reminders](../../src/watch.rs), [CLI tests](../../tests/cli.rs) and [page redaction test](../../src/serve.rs) `watched_logins_are_local_and_never_include_keys`
