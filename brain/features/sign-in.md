# Sign-in

`remuda login <name> [-p <cli>] [--force] [--no-browser] [--browser <id>]
[--window private|profile|normal] [--paste|--no-paste]` adds an account or renews an existing login. It checks the name first (`LoginTarget::read`), then prints the
provider's authorize URL before opening anything, saying whether any browser
will do or only one on this machine, for a sign-in that calls back to a local
port (`PendingLogin::local_only`: Claude and Codex unless `paste`). Pressing
Enter opens it here, in the
place the prompt names; it is still waited for meanwhile, and a pasted code
still finishes it. `--no-browser` prints the link and offers nothing.
For the same account, `remuda login work` keeps the label and updates
the CLI too if it still uses that login. It checks the account and capture
time again after the browser returns. Close any Codex or associated
`remuda run` sessions first. An unconfirmed live match blocks the write.
`--force` permits replacing an inactive login with a different account.
The page rejects a stale Add Account form if the name has since been taken.
Library callers use `LoginTarget::read` before authentication to renew.
Without that snapshot, [`save_login` and `save_login_if`](../../crates/remuda-core/src/capture.rs)
require a new name unless forced.
See [DEC-20261226-728f70](../decisions/DEC-20261226-728f70-active-sign-in.md).

## Through a proxy key

An opted-in key can start one browser or device sign-in at a time for an
existing verified login. The desktop receives the authorization link and
any device code. The proxy keeps the verifier, completes the exchange and
saves only a matching account after checking the key again. A new attempt
replaces an unfinished one on the same key. The user has ten minutes to
begin completion. See [DEC-20261226-182919](../decisions/DEC-20261226-182919-proxy-relogin.md).

## Where it opens

`[login]` in config.toml says where ([config.md](../architecture/config.md)),
and `--browser` and `--window` override it for one run (`browser::choose`):

- **browser**: one of the browsers remuda knows (`browser::BROWSERS`, by id:
  `brave`, `chrome`, `chromium`, `vivaldi`, `edge`, `opera`, `helium`, `ardia`,
  `firefox`, `librewolf`, `zen` and the beta, dev, nightly, snapshot, ESR or
  developer channels the table lists), when it is on `PATH`.
  Otherwise the desktop's default browser, which `xdg-settings get
  default-web-browser` names (waited for two seconds at most); its desktop
  entry must match one of the table's exactly, so each release channel runs
  its own executable and never the stable one. A browser set to one that is
  not installed falls back to the default the same way, so naming a known
  browser is also how to sign in when the default one is not in the table.
- **window**:
  - `private` (the default): `--incognito` (Chromium family), `--inprivate`
    (Edge), `--private-window` (Firefox family). Signing in as another
    account in the browser's normal profile would replace the claude.ai or
    ChatGPT session already there.
  - `profile`: the login's own browser profile,
    `<store>/.browser/<cli>/<name>/` (`browser::profile_dir`), created 0700,
    passed as `--user-data-dir=` with `--no-first-run
    --no-default-browser-check` (Chromium family), `--data-dir=` with the
    same two (Ardia, DEC-20261225-28a1e5) or `--new-instance --profile`
    (Firefox family). The profile keeps that account signed in, so signing it
    in again later can take a click rather than an emailed link.
    It holds the account's web session, so it stays under the store; `rename`
    moves it and `rm` deletes it.
  - `normal`: the browser as it is, in its own profile.

The browser is handed a private redirect file, never the URL, whose state
would otherwise be on a command line. With a browser not in the table (Snap
and Flatpak ones included), no such executable on `PATH` or no answer in time,
it falls back to `xdg-open` (`open` on macOS, [macos.md](../architecture/macos.md#browser)), which cannot be asked for a window, and the
prompt says "the default browser". With no display (`Choice::displayed`: on
Linux neither `DISPLAY` nor `WAYLAND_DISPLAY`, on macOS an SSH login) nothing
is opened: `login` does not
offer Enter, and the link is to be opened by hand.

A service (`dirs::is_service`, so `remuda-serve.service` behind the page)
started before the desktop session keeps the environment it started with,
which has no display. When it lacks one, `browser::choose` reads the
session's `DISPLAY`, `WAYLAND_DISPLAY`, `XAUTHORITY`, `XDG_CURRENT_DESKTOP`
and `XDG_SESSION_TYPE` from `systemctl --user show-environment`, where the
desktop puts them once it is up, and hands them to `xdg-settings` and to the
browser it starts.

## Per CLI

- **Claude Code**: the browser calls back to `localhost` on a free port, as
  Claude Code's own sign-in does, so the command waits (up to 10 minutes) and
  the browser must be on this machine; the prompt says so, and the page names
  the machine remuda runs on (its hostname, `machine` in `POST /api/login`). Once
  stored, the browser lands on Claude's success page. Other requests to the
  port, and callbacks with another attempt's state, are answered and ignored;
  a refusal ends it. With `--paste`, `[login] paste = true` or the page's
  checkbox, the sign-in ends on Claude's page that shows `code#state` instead,
  to paste, so the browser can be on any machine; a pasted state that does not
  match refuses the login. `login` also pastes when the session is evidently
  remote (`browser::remote`: `SSH_CONNECTION` or `SSH_TTY` set, or on Linux
  neither `DISPLAY` nor `WAYLAND_DISPLAY`), where a callback would never
  arrive; `--no-paste` asks for the callback anyway, over SSH or against
  `paste = true`. The page decides by its checkbox, since the server's
  environment says nothing about where the page is viewed, and always pastes
  when it is opened on another machine (below). Either way the code is exchanged, the profile
  fetched, and the credential is built the way Claude Code builds its own
  (`subscriptionType`, `rateLimitTier`, the `oauthAccount` block).
- **Codex**: the browser calls back to `localhost:1455` by itself, so the
  command just waits (up to 10 minutes). Port 1455 must be free, so not while
  `codex login` runs, and the browser must be on the same machine. Stray
  connections and callbacks from other attempts are answered and ignored; a
  denied consent with this attempt's state ends it. With `--paste`,
  `[login] paste = true`, the page's checkbox, or a remote session as for
  Claude (`--no-paste` keeps the callback), it is codex-cli's device sign-in
  instead: the link is `auth.openai.com/codex/device`, the prompt and
  the page show a code to type there from any machine's browser, and remuda
  polls for up to 15 minutes. Either way the stored account is the seat the
  new tokens name.

- **Grok and Kimi**: a device code ([device.rs](../../crates/remuda-core/src/device.rs)). The
  URL carries the code to approve, and remuda polls the token endpoint until
  the user approves or refuses, the code expires, or the page cancels. Nothing
  listens locally, so the browser can be anywhere. Grok's file is built the
  way the CLI writes one; Kimi's account is whoever `/me` says.
- **Cursor**: `cursor.com/loginDeepControl` with a PKCE challenge and a uuid;
  remuda polls `api2.cursor.sh/auth/poll` with the verifier until the tokens
  are there, backing off from 1 s to 10 s.
- **Antigravity**: `agy login --no-browser` runs in a private temporary home and
  remuda shows the link it prints. The pasted code, or the address the browser
  ends on, goes to it. `agy` then asks for a plan: remuda takes the only one.
  With several, or none, the sign-in stops and says so, and `agy login` followed
  by `remuda import` stores that account.
- **API keys** (GLM, opencode Go, DeepSeek, MiniMax, OpenRouter, Copilot):
  the key page opens and the pasted key is the login; Copilot's is a GitHub
  token, OAuth or personal, with no device flow. A sign-in that asks for more
  (`PendingLogin::fields`) asks it after the key: MiniMax's region, `global`
  by default or `cn`, and OpenRouter's optional management key. The prompt
  reads one line per field, an empty one taking the default; the page draws a
  select or an optional secret input and sends them to `/api/login/finish` as
  `fields`.

Saving takes the store lock and re-checks: a name taken meanwhile, or an
account already stored under another name, refuses the result. Replacing a
login of the same account keeps its label, and its creds go through
`Provider::synced`, so an OpenRouter key signed in again with no management
key keeps the stored one.

From the page opened on another machine every CLI can be added: Claude ends
with a pasted code and Codex with a device code whatever `[login] paste` says,
since a callback would go to the browser's own machine, and the rest never
called back. remuda opens no browser for it, the link is opened by hand there.

The page offers the same flow in two calls; see [web-page.md](web-page.md).

## Signing in on a watched machine

`remuda login --on MACHINE NAME` and the local Status page start with
the saved URL and proxy key. The page offers this action when the last check reported renewal permission. The desktop checks the provider link before
showing it. The [pinned verifier](../../src/watch/pin.rs) applies on begin, finish
and status refresh. Before sending the finish request, the desktop checks
the saved URL, fingerprint and key against the original registration. A change
detected then stops the request. A request already in flight can finish
against its original destination. The desktop checks the binding again
before refreshing status and skips the refresh if the watch changed.
The local page binds Begin to the displayed registration. When the login was
saved but the active CLI write failed, the desktop refreshes status and
directs the user to the server for recovery. See the [failure test](../../src/serve.rs)
`watched_sign_in_refreshes_status_and_reports_a_failed_active_install`.
See [DEC-20261226-e8741e](../decisions/DEC-20261226-e8741e-login-on.md).

## Sources

- [Two-store TLS test](../../src/serve.rs) `watched_sign_in_uses_the_pin_for_both_requests_and_refresh`

- [Desktop sign-in](../../src/watch/login.rs) `remote_login_checks_provider_links_and_binds_the_original_destination`
- [CLI tests](../../tests/cli.rs) `remote_login_sends_only_the_code_and_never_touches_the_local_login`

- [src/browser.rs](../../src/browser.rs) `choose`, `Choice`, `desktop_session`, `BROWSERS`, `profile_dir`
- [capture.rs](../../crates/remuda-core/src/capture.rs) `LoginTarget::save`, `import`
- [src/commands.rs](../../src/commands.rs) `login`, `signing_in_updates_only_the_matching_active_account`
- [crates/remuda-core/src/claude.rs](../../crates/remuda-core/src/claude.rs) `begin_login`, `start_login`, `finish_login`, `ClaudePending`
- [crates/remuda-core/src/callback.rs](../../crates/remuda-core/src/callback.rs) `Callback`
- [crates/remuda-core/src/codex.rs](../../crates/remuda-core/src/codex.rs) `begin_login`, `CodexPending`, `CodexDevice`
- [crates/remuda-core/src/device.rs](../../crates/remuda-core/src/device.rs) `DeviceFlow`, `DevicePending`
- [crates/remuda-core/src/cursor.rs](../../crates/remuda-core/src/cursor.rs) `CursorPending`
- [crates/remuda-core/src/antigravity.rs](../../crates/remuda-core/src/antigravity.rs) `AgyPending`, `Seat`, `Running`
- [crates/remuda-core/src/apikey.rs](../../crates/remuda-core/src/apikey.rs) `KeyPending`
- [Remote sign-in](../../src/serve/relogin.rs), [key switch](../../web/src/components/Proxy.tsx) and [key and account tests](../../src/serve.rs) `proxy_relogin_requires_the_same_key_and_account`
