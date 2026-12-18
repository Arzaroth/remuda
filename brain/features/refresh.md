# Token refresh

Access tokens live hours (Claude) to days (Codex). A stored credential nobody
refreshes goes stale, and Claude's refresh token eventually expires too, so
anything reading the store (TokenGauge) needs the inactive ones kept fresh.

`remuda refresh [name] [--force] [--within MIN]` refreshes every inactive
credential whose access token expires within `MIN` minutes (default 60), or
has no known expiry. `--force` refreshes regardless; a name narrows it to one.
The active credential is skipped while its access token is fresh or only just
expired: the CLI owns it (a named active one says so). See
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

When the report lists anything refreshed, the command asks TokenGauge's daemon
to fetch at once (`gauge::nudge`), so a login it skipped as expired gets its
figures back without waiting for its next poll. A run that refreshed nothing,
such as most timer runs, leaves TokenGauge alone. The page's refresh always
asks, since someone is looking at it.

## The active login

A CLI in use renews its login before the access token runs out, so a token
that has been expired for `[refresh] active_after` minutes (15 by default,
[config.md](../architecture/config.md)) most likely belongs to a CLI that was
closed or a machine that slept. It is a heuristic, not a proof: a CLI started
in the same moment would renew it too, and the write over the login read
below is what catches that. `refresh` then renews it in
place (`ops::refresh_active`), so the next start of the CLI does not have to,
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
leaves it to the CLI as before. The proxy and keep-warm still never refresh
it ([proxy](../decisions/DEC-20261218-903240-unrestricted-proxy-keys-spend-active-login.md), [keep-warm](../decisions/DEC-20261218-e8c63f-keep-warm-spends-active-login.md)).

## Sources

- [src/commands.rs](../../src/commands.rs) `refresh`
- [crates/remuda-core/src/ops.rs](../../crates/remuda-core/src/ops.rs) `refresh_entry`, `refresh_active`
- [src/config.rs](../../src/config.rs) `Refresh`
- [crates/remuda-core/src/claude.rs](../../crates/remuda-core/src/claude.rs) `replan`, `apply_plan`
- [src/runs.rs](../../src/runs.rs)
- [systemd/remuda-refresh.timer](../../systemd/remuda-refresh.timer)
