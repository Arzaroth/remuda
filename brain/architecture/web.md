# The local page

`remuda serve [--port 7429] [--no-browser]` binds `127.0.0.1`, and other
addresses only for [remote access](#remote-access), which is off by default. It
prints `http://127.0.0.1:<port>/#<token>`, and opens it. The token is 32 random
bytes, base64url. The browser is not given the URL as an argument (every local
user can read a command line): remuda writes a redirect page to
`$XDG_RUNTIME_DIR/remuda/open-<random>.html` (0600, in a 0700 directory; one
per open, removed ten minutes on) and opens
that. The same goes for the sign-in URLs `login` and the page open, which go
to a private window when the default browser allows it.

The page reads the token from the fragment (fragments never reach a server log
or a `Referer`), keeps it in `sessionStorage`, strips it from the address bar,
and sends it as `X-Remuda-Token`. A tab opened from one of the page's links
starts without it, so before its first request it asks the other tabs over the
BroadcastChannel `remuda-token` (same origin only, so only this server's
page), and waits a second for an answer before giving up; every tab holding
the token answers (`web/src/token.ts`). A tab left from an earlier `serve` on
the same port answers too, with a token the server no longer takes, so the
new tab tries each answer on `GET /api/token`, which answers `{}` to a
request carrying the token, and keeps the first one it takes. Only a 200
counts: a full server's 503 comes before the token is checked.

## Finding a running page (`served.rs`)

Once listening, `serve` writes two files into the same runtime directory
(`paths::runtime_dir`, the store when `$XDG_RUNTIME_DIR` is unset):
`serve.url`, the URL with its token (0600), and then `serve.json`,
`{pid, started, port, version}`, which holds no secret and is what other
programs read to learn a page is up. `started` is the process's start time,
field 22 of `/proc/<pid>/stat`. Nothing removes them: a page that stopped is
told apart by `/proc/<pid>/stat` no longer giving that start time (the
process is gone, or the pid was reused) or its port no longer answering, and
the next `serve` overwrites both. Two pages on two ports: the last one started
wins.

`remuda open [--no-browser] [--add]` (`served::find`) takes the URL only when the
status passes that check and `serve.url` names its port, then opens it through
a redirect file like everything else (or prints it). When nothing serves and
`remuda-serve.service` is found in the user unit search path, it runs
`systemctl --user reset-failed` and `start` on it and waits up to 10 s for the page. `--add` puts
`?add` in front of the fragment (`served::adding`); the page keeps that query
past taking the token and, once the state has loaded, drops it so a reload
does not open the sheet again, then opens the add-account sheet. TokenGauge's `+`
button runs this.

## Under systemd

On macOS `serve` is a LaunchAgent instead ([macos.md](macos.md#services)).

`systemd/remuda-serve.service` runs `remuda serve` with `REMUDA_SERVICE=1`.
It restarts 30 s after a failure and gives up after five starts in ten
minutes; `remuda open` runs `systemctl --user reset-failed` before it starts
the unit, so a unit that gave up starts again. `serve` then:

- checks the directories record like the scheduled refresh
  ([distribution.md](distribution.md)), printing one line per CLI it would not
  serve and leaving those CLIs out of the page, auto mode and the proxy, so
  one CLI it cannot vouch for never stops the others. The config check still
  knows a CLI left out (`App::leaving_out`), so `[auto]` and `[warm]` entries
  naming its stored logins stay valid and the page can save. A CLI left out
  stays out until the service restarts, even once `remuda ls` has recorded it;
- prints the URL without its token, since stdout is the journal;
- opens no browser at start. Sign-ins still open their private window when
  the user manager has a display.

## Restarting on an update

A remuda update made from the page under the service ends in `sync-units`,
which restarts the service, and a new `serve` draws a new token, which the
open page does not have. So before it, the page's process writes
`serve.handoff` beside `serve.url`, `{port, at}` and no secret, and the next
`serve`, under the service only, takes the token from `serve.url` when the
marker names its port and is under a minute old. The marker is removed
whether it was taken or not, so any other restart draws a new token.

## Guards (`App::handle`)

1. `Host` must be `127.0.0.1:<port>` or `localhost:<port>`: defeats DNS
   rebinding. With remote access on, a configured name passes too.
2. An `Origin`, when sent, must be that same listener: defeats a cross-site
   `fetch` from another tab.
3. Every `/api/` call needs the token, or a session when it came for a
   configured name. `GET /` and `GET /favicon.svg` (the
   icon, `assets/remuda.svg`, compiled in) are served without it; neither holds
   data.

## Remote access

Other machines reach the page once `<store>/.remote.json` (`{enabled, listen,
names}`) says so and a password is set ([decision](../decisions/DEC-20261224-386e1b-remote-page-behind-a-password.md)).
`App::remote_on` needs all of `enabled`, a password and one name; short of
that every request is judged by the three guards above and nothing else
listens. The page's Remote access view and `remuda remote` both write it.

**Listening** (`remote/doors.rs`). `App::keep_remote` runs every 5 s on its own
thread and opens a listener, on the page's port, for each address in `listen`
that the machine has (`interfaces::here`). One it does not have yet, as
Tailscale's at boot, or that another program holds, is tried again on the
next round, while loopback is served all along; the journal gets one line when
the reason changes. `0.0.0.0` and `::` stand for each address the
machine has, so `127.0.0.1` keeps its own listener. Loopback and link-local
addresses are refused as `listen`. Remote connections have their own 32
slots, and pages open on other machines have 8 event streams of their own,
whichever listener they came by, so they never take the local page's.

**Which rules apply** (`App::admit`). A request carries the door it came in by:

| | Loopback listener | Remote listener |
| --- | --- | --- |
| `Host` is this listener's own | the local page, by token | 403 |
| `Host` is a configured name, with no port or the page's | a front end (`tailscale serve`), by session | by session |
| Any other `Host` | 403 | 403 |
| `X-Forwarded-For`, `X-Forwarded-Proto` | read | ignored |

`Origin` must be `http://` or `https://` followed by exactly the `Host` sent.
A write authorised by the cookie must carry one. Tailscale's identity headers
are never read. A name is a host name or an address, never a wildcard,
`localhost` or a loopback address (`remote::host_name`).

**Password and sessions** (`remote/auth.rs`). `<store>/.remote-auth.json`
(0600, written under `.remote-auth.lock`) holds the password's argon2id hash
and, for each session, the SHA-256 of a random 256-bit secret and when it was last
renewed. The secret itself is only in the browser's cookie: `HttpOnly`,
`SameSite=Strict`, named `remuda-<port>` over http and `__Host-remuda-<port>`
with `Secure` over https. A session lasts 90 days from its last renewal, which `GET /api/token`
makes at most once a day; past 64 the oldest goes. Being on disk, it outlives a
restart. Neither file is exported.

The first password comes from the page opened locally or from `remuda
remote password`, which reads it from the terminal without echo or from the
first line of stdin; a signed-in browser changing it gives the current one.
Signing out ends every session the browser sent, since one signed in over
http and https sends both cookies to the https page. A new password ends every session but that of the browser that set it, and the
command ends them all. Turning remote access off ends them too and keeps the
password; turning it on again ends any that an interrupted turning off left. A request can wait long after its check, on the store's lock or on
a sign-in at the provider, so its session is checked again before it changes
anything, and a password or a sign-in that rests on a password replaced
meanwhile is refused. An open event stream asks again on each 2 s round, so it closes with
its session.

**Wrong passwords**. After five from one address (one /64 for a public IPv6
one) the next
try waits 5 s, doubling to 15 minutes, answered 429 with `Retry-After` and
without looking at the password. After 50 from everywhere the next from
anyone waits up to 30 s, and every further wrong one starts that over, so
someone with many addresses can keep other machines from signing in. Whoever
holds the token is counted apart and never waits for them. Behind a front end the
address is the last one in the last `X-Forwarded-For` line. Counts are in memory. One
password is hashed at a time.

**On the page.** A 401 with `signIn: true` draws the sign-in form in place of
the page. Over plain http from another machine a browser offers neither the clipboard
API nor Web Locks: `copy.ts` falls back to a selection, and `lead.ts` elects
the tab that follows the event stream by a lease in `localStorage`.

The firewall verdict is the proxy's check ([proxy.md](proxy.md#reaching-it-from-other-machines-modrs-firewallrs))
asked for the page's port and the interface that holds the address.
On Tailscale's interface ufw's closed verdict is given as unknown, since
Tailscale adds its own accept rule ahead of ufw's.

## The listener (`http.rs`)

remuda reads requests itself rather than through an HTTP library, because the
order matters: the request line and headers are read within a 5 s deadline and
a 16 KiB cap, `App::check` decides from them alone whether the request may be
served, and only then is a body read, at most 64 KiB, within the same
deadline. A client without the token never gets to make remuda wait on a
body. A chunked body gets a 411. At most 32 connections are handled at once;
the next gets a 503 and is closed. Each runs on its own thread, because a
Codex `login/finish` holds its request open until the browser calls back, and
a thread that cannot start is a refused connection rather than a stopped
server. Every answer but the event stream below closes the connection after
draining what the client sent, so it is not reset before it reads the
answer: for at most 300 ms in all. A 503 is drained the same way on a thread
of its own, up to 16 at once; past those, on the accepting thread, only what
has already arrived is, so no client without the token can hold a slot past
its deadline or stall the accept loop.
Responses carry `Cache-Control: no-store`, `nosniff` and `no-referrer`.

`GET /api/events` is the one answer that stays open. After the guards (so
only a holder of the token gets one), it takes one of 8 stream slots, inside
the 32 connections, or gets a 503. It sends the head and `: connected`, then
every 2 s compares `App::fingerprint`, the path, modification time and size
of the store's `*.json` and `*.jsonl` files (the log included, so a new line also starts a round of auto mode and keep-warm), one directory level down, of TokenGauge's
snapshot and its two window histories (a fleet sync cycle rewrites the view without the snapshot) and of `config.toml`, links followed, with the counts of firewall changes and of proxy attempts, and sends `data: changed` when it moved. Other files
in the store are left out: the temp files writes go through, and the redirect
pages kept there when `$XDG_RUNTIME_DIR` is unset. `App::streams` names the
route; the listener serves it itself, since it outlives one `Response`. After 15 s with nothing
to send it writes a `: ` comment, so a client that vanished is found by the
failed write. The client has nothing to send after its head, so anything it
sends, or its closing the connection, ends the stream and frees the slot.
Reading the state writes in the store only when it brings the live login
forward or confirms an unverified entry, which the next read then finds done
(and, on a fresh store, creates `.lock`, which is not JSON), so a page that
reloads on `changed` does not keep waking itself.

What the limits do not stop: another local user holding the free connections
(32, less one per browser following the page), re-opened every 5 s, keeps the
page answering 503. That is a nuisance with no
access to anything, and it ends when they stop.
Someone who reaches a front end on this machine shares those 32 with the
local page and can do the same; one who reaches a remote listener cannot.

## API

The [local mesh editor](../../web/src/components/Mesh.tsx) uses authenticated
`POST /api/mesh` for reads and versioned changes. [The handler](../../src/serve/mesh.rs)
rejects remote console callers, tests pairing before saving, and omits the
outbound key and pin from responses. [Tests](../../src/serve/mesh/tests.rs)
cover registration, stale versions and discovery.


| Route | Does |
| --- | --- |
| `GET /api/token` | `{}`: a new tab checks a token another tab offered |
| `POST /sign-in` `{password}` | For a configured name only: sets the session cookie; 401 for a wrong password, 429 with `Retry-After` when told to wait |
| `POST /api/session/end` | Sign this browser out |
| `POST /api/remote` `{enabled?, listen?, names?}` | Save remote access, and open or close its listeners to match; refused without a password or a name |
| `POST /api/remote/password` `{current?, password}` | Set or change the password; `current` is needed once there is one |
| `GET /api/state` | Same JSON as `ls --json`, plus `providers`, `health`, `usage` and `auto` (each CLI's last auto mode round, `{enabled: false}` for one it is off for, or `error` for a config it cannot read) |
| `GET /api/events` | A server-sent event stream: `data: changed` when the page should reload the state |
| `POST /api/proxy/traffic` `{after?}` | The proxy's latest attempts and the logins it lets rest ([../features/proxy.md](../features/proxy.md#what-the-page-watches)) |
| `GET /api/log` | `{events}`: the log's latest 500 events, oldest first ([../features/log.md](../features/log.md)) |
| `GET /api/config` | `{config, version, problems, path}`: the config as JSON, the version to save against, what auto mode cannot act on |
| `POST /api/config/check` `{config}` | `{problems}` for a config the page has not saved, a malformed one reported `at: "config"`; a login not stored is one only when config.toml does not name it already |
| `POST /api/config` `{config, version}` | Save it ([config.md](config.md)), refused with any problem or when the file changed since `version` |
| `POST /api/use` `{name, discard?}` | Switch, then nudge TokenGauge |
| `POST /api/import` `{provider?, name, force?}` | Store the live login |
| `POST /api/label` `{name, text?}` / `rename` `{name, to}` / `remove` `{name}` | As the commands |
| `POST /api/refresh` `{name?, force?}` | Refresh inactive credentials, then nudge TokenGauge |
| `POST /api/reset` `{name, kind?}` | Spend one of a Claude login's banked usage-limit resets with its own token, of `kind` (`session`, `weekly`, `full`, `fable`) when given, refusing any other value, a non-string included, rather than spending the next grant. The usage endpoint says which grant. When it answers 429 and a `kind` was given, the grant is the one TokenGauge names, if its figures can be trusted. One that got no answer is finished before another is chosen. Log confirmed grant details and nudge TokenGauge |
| `POST /api/login` `{provider?, name, force?, paste?}` | Begin a sign-in, opening nothing yet: `{id, url, needsCode, asksFor, fields, localOnly, userCode, machine, opensIn}`, `fields` being what it asks beside the code (`[{name, label, choices}]`, empty for most), `userCode` being the device code to type at `url` (null when there is none), `machine` being the hostname a callback sign-in's browser must be on; `paste` defaults to `[login] paste` |
| `POST /api/login/open` `{id}` | Open its link where `[login]` says: `{opened}` |
| `GET`/`POST /api/login/settings` `{browser?, window?, paste?}` | Read or save `[login]`: `{browsers, browser, window, paste, opensIn}` |
| `POST /api/login/finish` `{id, code?, fields?}` | Finish it, with `fields` the answers by name, and store the result |
| `POST /api/login/cancel` `{id}` | Abandon it; a waiting callback (Codex, Claude) stops and frees its port, and a `finish` already under way stores nothing |
| `GET /api/routing` | Local rules, version and account choices with identity digests and verification status |
| `POST /api/routing` `{routing, version}` | Validate and save the complete ruleset if the version still matches |
| `POST /api/routing/preview` `{routing, provider, location}` | Evaluate a draft for an absolute path or repository and optional login without syncing |
| `POST /api/proxy/settings` `{enabled?, port?, lan?}` | Save the proxy's settings and start, move or stop it to match |
| `POST /api/proxy/keys` `{name, scope?: {aliases, fallback?, policy}}` (a single `alias` is still read) / `keys/remove` `{id}` | Make or remove a proxy access key |
| `POST /api/usage/spend` `{days}` | `{export, logins}`: TokenGauge's `--usage-json` from the first day of the range, and every stored login by the digest it names logins with, then each removed one the ledger names (`removed: true`). A row recorded under a Claude login's bare account (before logins were keyed on their organization) is moved to the login's own digest when one stored login holds that account (`usage::aliases`), and Value's weeks recorded under it likewise; an account two logins hold, or any while a stored login cannot be read or its sidecar does not vouch for it, keeps its bare digest, named after the first. The answer carries those moves as `aliases`, which Value reads from the same cached answer; or `{unavailable}` saying why there is none ([../features/web-page.md](../features/web-page.md#usage)) |
| `GET /api/versions` | `{tools, checkedAt}`: for remuda and TokenGauge, `installed`, `current` (null for a TokenGauge that does not answer `--version`), `latest`, `available`, `held` (why the page cannot update it), `url`, `releases` (`{version, published, url, notes}`) and `error` when GitHub could not be asked; the answer is kept 15 minutes ([../features/web-page.md](../features/web-page.md)) |
| `POST /api/versions` `{force?}` | The same, asking GitHub again when `force` |
| `POST /api/versions/update` `{tool}` | `{message, restarting}`: update `remuda` or `tokengauge` |
| `POST /api/usage/value` | Returns `{weeks, logins, matchedUntil}` with weekly windows newest first. Each week has `{provider, login, account, openedAt, endsAt, open, missingFinal?, fable?, plans?, baseline, missingBaseline, excludedUsd, used, meter, usd, usdPerPercent, unattributedUsd, partial, unpriced, unattributedUnpriced, offer?, weekOpenedAt?, continues?, unsplit?, intervals?}`. Times are in ms. Each `plans` entry records `{at, name, weight?}`. A mixed week has a null rate and no model intervals. A Claude week cut where a usage offer began or ended comes as two parts: `offer` is the rate in force, `weekOpenedAt` when the whole week opened, and `continues` marks a part that ends at the cut. `unsplit` marks a week with no reading to cut it at, whose rate is null. Only shared Claude weeks include intervals of `{from, until, used, usd}` with the change in weekly percentage points and API dollars by model. Spend covers up to 400 days by hour, or by day without `--by-hour`. A silent machine can limit the intervals to `matchedUntil`, otherwise null. Returns `{unavailable}` when TokenGauge cannot export or its history cannot be read ([Value](../features/web-page.md#usage)). |
| `POST /api/usage/requests` `{days}` | `{since, rows}`: the proxy's request log over the range, summed per quarter hour (every time zone splits its days on one), provider, model, login, key name and outcome |

For `/api/usage/value`, `value::history` reads the modification time and
contents from the same file handle. If that file already shows a Claude
week closed before its deadline and no successor, `value::weeks` uses
the last reading for `endsAt` even after the deadline passes. A rewrite
can erase that evidence. See [the closure test](../decisions/DEC-20261222-bb6772-value-early-closure.md).
When `Span::merge_week` combines duplicate weeks, it retains earlier
closed readings separately for overlap trimming and the pre-reset
percentage in `Span::split_at`. Only retained samples can supply a
post-reset baseline. For a Claude trail still open in a file written
before its deadline, `value::weeks` returns `open: false` after expiry and
`missingFinal: true`, with a null rate and no model intervals.
`apply_offers` preserves this on both parts of the week.
See [reset and offer boundary tests](../decisions/DEC-20261223-8012f5-value-reset-boundaries.md)
and [incomplete week tests](../decisions/DEC-20261223-8281ea-value-incomplete-weeks.md).
`Span::trim_overlap` assigns plans by opening time even between polls.
`apply_resets` then adjusts the split for confirmed resets. The [fleet tests](../decisions/DEC-20261223-c0c773-value-fleet-plans.md)
cover both device orders and a missed refill. The server leaves the
history files untouched.

Pending sign-ins live in memory, one per provider; starting another cancels the
previous one. `finish` stores its login only if it is the one that takes the
sign-in out of that map, so a cancel that lands during it wins. `App::api` takes the store lock once for every route except the
`/api/login` ones, which lock only to save (`capture::save_login`), and the
`/api/usage` and `/api/versions` ones, which only read, ask GitHub and run
TokenGauge or an update, so a slow one holds up nothing else; `/api/token`
answers before it too. The name
check before a sign-in and the "stored ..." message are `commands::begin_login`
and `commands::stored_message`, shared with the CLI.

The nudge (`gauge::nudge`) writes `{"cmd":"refresh"}` to `tokengauge.sock`
beside the snapshot, the command TokenGauge's own refresh button sends its
daemon, and waits up to a second for the ack. With no daemon listening it does
nothing. TokenGauge still does the fetching ([decision](../decisions/DEC-20261218-376ba3-tokengauge-reads-remuda-writes.md)).

`/api/state` reports each CLI's live login as `signed_out`, `stored` (with
`confirmed`), `unstored`, `foreign` (an API key; the page says only
`remuda use --discard` replaces it) or `unreadable` (with the error).

`proxy` is the proxy's settings and state ([proxy.md](proxy.md)): `enabled`,
`port`, `lan`, `host` (the LAN address with `lan`, null when none was found,
else `127.0.0.1`; the base URLs fall back to `127.0.0.1`), `firewall` (null, or `name`, `open` true, false or
null, and the `commands` that open the port; only while it is on with `lan`,
and only once the background ask has answered),
`running` (the bound port, or null), `error` (why it could not bind,
or why `.proxy.json` could not be read),
`baseUrls` (`openai`, `claude`), `keys` (`id`, `name`, `key`, `created`) and
`routes` (per provider the proxy can spend: `provider`, `models`, `formats`).
`.proxy.json` sits at the store's root, so `App::fingerprint` follows it
already.

`remote` is remote access: `enabled`, `on` (in force), `error`, `password`
(whether one is set), `shortest`, `port`, `listen`, `names`, `urls` (`url`,
`front` for one that needs a front end), `addresses` (`interface`, `address`)
to pick from, `doors` (`address`, `interface`, `error`, `firewall`),
`sessions` (how many), `here` (this request came from another machine) and `session` (it
rests on a cookie).

`health` is `vitals`, the checks `remuda doctor` makes
([features/doctor.md](../features/doctor.md)), then `tokengauge` (whether the
snapshot exists) and `switchedAt` (provider id to the time of its last
switch, `runs::switches`). A unit's state comes from systemd's user unit
search path in its order (`paths::systemd_user_units`: the config directory,
`/etc`, the runtime directories, the data directory and `$XDG_DATA_DIRS`,
`/usr/local/lib`, `/usr/lib`, `units::state`): `masked` when the first copy of
the unit is a link to `/dev/null`, `enabled` when a link to it under the
target's `.wants` directory that still resolves exists in any of them,
`disabled` when only the unit does, else `absent`. An enabled timer that was
stopped still reads as enabled, and shows as a late last run.

The `inferfolio::snapshot` reader accepts both legacy arrays and current
snapshots. It also reads the window keys and samples from history.

`usage` is `gauge::read` of TokenGauge's snapshot, or null. The snapshot is
where TokenGauge puts it: the top-level `cache_file` of its config
(`$TOKENGAUGE_CONFIG`, else `$XDG_CONFIG_HOME/tokengauge/config.toml`),
unless that is TokenGauge's old temp path, which TokenGauge itself replaces
with the default `$XDG_STATE_HOME/tokengauge/tokengauge-usage.json`. It is
read only when it is a regular file, and at most 4 MiB of it. `usage` holds
`updatedAt` and, per provider id, `stale`, `staleReason`, `askedAt` (the payload's own
`usage.updatedAt`: TokenGauge carries a login it is not signed into between
asks, so it can be older than `updatedAt`), `error` (from the
snapshot's top-level `errors`, where TokenGauge files a fetch that failed with
nothing cached), `credentialState`, `planWeight` (TokenGauge's nominal plan multiplier, when it knows one: any positive number, since a Claude Team seat is 1.25 or 6.25), `plan` (the snapshot's `usage.loginMethod`, the plan as TokenGauge names it, such as Grok's tier, which no credential file holds), `windows` (`title`, `usedPercent`,
`resetsAt`, `trail`), placeholders dropped, a window whose `resetsAt` has passed
shown at 0% with no `resetsAt` (TokenGauge keeps a login's figures while it
cannot fetch, so they can predate a reset; auto mode reads them the same way),
and no `trail`. `trail` is the window's `[ms, percent]`
samples from TokenGauge's window history beside the snapshot
(`value::history_paths`, read in order: `tokengauge-window-fleet.json`, the
fleet's view, while TokenGauge's fleet sync keeps one, else
`tokengauge-window-history.json`; its trail for the same provider, credential
and window: `primary`, `secondary`, `tertiary`, or an extra window's id, else
title), from the window's opening on; null when the file or the trail is
missing, its `resetsAt` has passed, or it is not the window's reset (the
fleet's view can hold another machine's later instance under a login's name;
resets within a twentieth of the window, an hour at most, are one). `past`
is the closed instances of the same window TokenGauge kept the samples of
(its `closed` records with `samples`, eight weeks of them since TokenGauge
0.61), oldest first, each `{openedAt, samples}` with `openedAt` in ms.
The Quota page draws its pools from these trails
([web-page.md](../features/web-page.md#quota)).
`bankedResets` (`available`, `expiresAt`, and `kinds`,
`[{kind, count, expiresAt, clears, idle}]` with `kind` one of `session`,
`weekly`, `full`, `fable`, `clears` the window keys it resets when TokenGauge
names them and `idle` true when every reset of that kind would clear nothing
now, when TokenGauge splits the count: the Claude resets TokenGauge
counts usable, null when none are left), and `accounts`: the same fields per stored
credential name. TokenGauge 0.37 (snapshot schema 2) names the credential a
payload or an error belongs to in its `credential` field; those go under
`accounts`, the rest stay at provider level. A row takes its own entry in
`accounts`, looked up as an own key. The active login without one falls back
to the provider-level figures, which are then the live login's. When
`accounts` is empty the snapshot names no credential, so the provider-level
figures belong to the active login and are shown only when the snapshot is
newer than its last switch.

`shown` is the page's figures, worked out from the rest by
[shown.rs](../../src/shown.rs) so the page only draws: per CLI, `usage` (the
provider-level figures, or `{behind: true}` while the snapshot is older than
the last switch), `accounts` (what each stored login's card shows, by the
lookup above, `{passive}` or `{missing}` when TokenGauge has nothing for it),
`weighable`, and `weighted` and `absolute`: every window added up across the
logins that report it, each with `title`, `weighted`, `used`, `of`, `pooled`,
`parts` (`name`, `active`, `window`, `weight`), `widths` and `leftOut`.
`offers` lists the usage offers that change how fast the CLI's windows fill
(`{from, until, rate}`, times in ms), empty for all but Claude. The sum
is `inferfolio::plans`, the same code TokenGauge's ALL PLANS header runs, so the
two cannot disagree. `App`
takes both locations as `Places`, so tests point them at a temporary
directory.

The page is written in Solid and TypeScript under `web/`, and Vite with
`vite-plugin-singlefile` builds it into one self-contained `serve.html`,
scripts and styles inlined, which `serve.rs` compiles in (`include_str!`).
`build.rs` runs that build into Cargo's `OUT_DIR` whenever a file under `web/`
changes, so compiling remuda needs Node, pnpm and a `pnpm install` in `web/`,
and stops with that advice when `web/node_modules` is missing. It runs Vite
with `node`, not `pnpm`: a `pnpm` other than the one `package.json` pins
would download the pinned one, which an offline build cannot. Nothing built
is committed. `pnpm dev` serves the source with hot reload and
passes `/api` to a running `remuda serve` on `$REMUDA_PORT` (7429 by
default), dropping the `Origin` it would refuse; open
`http://localhost:5173/serve.html#<token>`. That is harmless only while Vite
binds localhost: `pnpm dev --host` would let another machine through the
Origin check, leaving the token as the only guard. The page makes no external
requests and has a light and a dark theme and three looks; its fonts
(Archivo and Schibsted Grotesk, Latin subsets, from `@fontsource-variable`)
and the provider marks and colours (`web/src/icons.ts`) are inlined too.
`icons.ts` is `inferfolio::brands` written out, the table TokenGauge draws from:
`tests/brands.rs` fails when it differs from Inferfolio, and
`REMUDA_BLESS=1 cargo test --test brands` rewrites it. A mark is tinted in its
`mark` colour and accents use `color` (`brand.ts`); either one missing is the
page's ink, so Grok, Z.ai and opencode are drawn in ink, and Kimi's K too,
beside the blue dot its mark carries. Where the marks and the fonts come from,
and their licences, is in `THIRD-PARTY.md`. It reads `/api/events` through `fetch` (an `EventSource`
cannot send the token header). A browser allows only about 6 connections per
host across all its tabs, so one tab follows the stream, holding the Web Lock
`remuda-events`, and passes each change to the others over the
BroadcastChannel `remuda-changes`, saying whether the stream had been down; when it closes, the next tab takes the lock.
Every tab reloads the state on each `changed`, on the stream reconnecting, and
every minute, which keeps the relative times current and catches what the
stream does not watch: the CLIs' own files (a sign-in made in the CLI) and the
systemd's files (the units' state, whether the user lingers), which show within a minute.
Only the newest load is drawn, so a slow one never overwrites a later one. A dropped stream is retried after 1 s,
doubling to 30 s; a 401 (the server restarted with another token) stops it
and frees the lock for another tab.
None of these reloads happens while an editor is open, a confirmation is
armed or an input in the list has the focus. A focused button does not hold
them: Solid keeps the rows' buttons across a redraw, so a clicked one keeps
the focus.

## Sources

- [src/serve.rs](../../src/serve.rs)
- [src/serve/remote.rs](../../src/serve/remote.rs), [its tests](../../src/serve/remote/tests.rs)
- [src/remote/](../../src/remote/), [src/interfaces.rs](../../src/interfaces.rs)
- [src/served.rs](../../src/served.rs)
- [src/versions.rs](../../src/versions.rs)
- [src/http.rs](../../src/http.rs)
- [web/](../../web/), built by [build.rs](../../build.rs)
- [src/main.rs](../../src/main.rs) `Serve`, `open`
- [systemd/remuda-serve.service](../../systemd/remuda-serve.service)
