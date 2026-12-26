# Providers

`Provider` ([provider.rs](../../crates/remuda-core/src/provider.rs)) defines how core manages a CLI's
logins. The application adds [inference support](../../src/proxy/providers.rs). `creds` is always the store's shape for that CLI.

| Method | Meaning |
| --- | --- |
| `id`, `name` | `claude` / "Claude Code", `codex` / "Codex", `grok`, `kimi`, `cursor`, `antigravity`, and the key providers `glm`, `opencode`, `deepseek`, `minimax`, `openrouter`, `copilot` |
| `home` | The directory the CLI keeps its login in, as this process resolves it |
| `access_token`, `refresh_token`, `expires_at`, `refresh_expires_at`, `plan` | Read from `creds` |
| `live` | The login the CLI is signed into, in store shape, or none |
| `synced` | The stored credential once `live` is synced into it, or once a sign-in of the same account replaces it (`capture::save_login`): `live` by default; a key provider merges it over the stored one, so a field only the store holds (OpenRouter's `management` when the shell sets none) survives |
| `foreign_login` | A live login `live` skips because it cannot be stored (an API key), described |
| `live_identity` | Who the CLI's own files say that login is (`Identity`) |
| `identify` | Whose tokens these are, per the tokens or the provider, never a file beside them |
| `install` | Make an entry the live login |
| `signs_out` | Whether `sign_out` is implemented, which the page's Sign out follows (false by default) |
| `sign_out` | Take the live login out of the CLI's files and keep the rest ([../features/switching.md](../features/switching.md#signing-out)); refused by default, as for an API key |
| `lock_live` | A lock other writers of the live login share, held by a switch (none by default) |
| `refresh` | Rotate the tokens in place; returns the account the endpoint answered for |
| `renews` | False for an API key, which `refresh` skips (true by default) |
| `portable` | Its tokens work from two machines at once, so `export` copies them rather than listing the login to sign in again: `!renews()` by default, true for Cursor |
| `env_line` | The `export` line `remuda env` prints, for a key read from the environment |
| `begin_login` | Start a sign-in, returning a `PendingLogin`, whose `fields` are the answers it asks for beside the code (`Field`: a name, a label, and choices whose first is the default, or none for optional text), passed to `finish_with` |
| `redeem_reset` | Spend one of the login's banked usage-limit resets (Claude only; the others refuse) |
| `live_file` | The file the live login is read from, whose mtime dates a login changed outside remuda in the attribution ledger; none for a key the environment supplies or opencode 2's database, which every session writes ([../features/switching.md](../features/switching.md#whose-spend-it-is)) |
| `run_sessions` | How to read the session id a running CLI process is in, for the ledger's `run` lines: Claude Code's `sessions/<pid>.json` (`claude::session_of`); none for the others |
| `run_spec`, `relocated` | What `remuda run` starts, the variable that moves the CLI's files and the files a session copies; the provider reading a session's directory ([../features/run.md](../features/run.md)). Claude Code, Codex and Grok only |
| `access_only`, `run_sessions` | Taking the refresh token out of a copy that must not renew; the sessions a `remuda run` process has run |
| `formats`, `upstream`, `shape` | What the proxy may send a login's inference endpoint, where, and with what ([proxy.md](proxy.md)); none by default, as for Cursor |

Another CLI is one more implementation plus a line in `main.rs` (the
`PROVIDERS` list for `-p` and the provider arrays) and in `serve`'s list. Token
requests go through [oauth.rs](../../crates/remuda-core/src/oauth.rs), which also turns a refused
refresh token into "sign this credential in again". Explicit grant errors
and Cursor's logout signal carry a typed refusal. The proxy checks
`oauth::Rejected` directly so it can still name the sign-in command if
saving the refusal fails. Unexpected responses report only the status.
See [the refusal tests](../../src/commands.rs), [Cursor tests](../../crates/remuda-core/src/cursor.rs)
and [the proxy test](../../src/serve.rs) `the_proxy_only_asks_for_sign_in_on_a_definitive_refusal`.

## Claude Code

- Files: `.credentials.json` (`claudeAiOauth`) and `.claude.json`
  (`oauthAccount`), both under `CLAUDE_CONFIG_DIR` when set, else `~/.claude`
  and `~/.claude.json`.
- On macOS the object `.credentials.json` holds lives in the login Keychain
  instead, as the generic password `Claude Code-credentials` (with
  `CLAUDE_CONFIG_DIR` set, `Claude Code-<first 8 hex of its SHA-256>-credentials`)
  for the account `$USER`, and the file is only Claude Code's fallback, read
  when the Keychain has no such item. `SecureStorage`
  ([securestorage.rs](../../crates/remuda-core/src/securestorage.rs)) reads and writes it the same
  way, through `/usr/bin/security` ([keychain.rs](../../crates/remuda-core/src/keychain.rs)):
  - read: the item when there is one, else the file. A Keychain locked in
    this session (over SSH) that holds the item is an error naming
    `security unlock-keychain`; one without it reads the file, as Claude
    Code does.
  - write: under Claude Code's own lock (the directory
    `.storage-write.lock`, which Claude Code takes over after 15 seconds, so
    a thread keeps it fresh while remuda holds it, and it is removed only
    while it is still the directory remuda made), compare the item with
    what was read, then `add-generic-password -U` through `security -i` on
    stdin, and read it back. The JSON goes as printable ASCII, anything else
    as `\u` escapes, since `security -w` prints other bytes as hex (which a
    read decodes). An item too long for that one 4096-byte line is written
    whole to `.credentials.json` and the item deleted: Claude Code then reads
    the file, and moves it back into the Keychain on its next write. The file
    is written over only while every key it holds is the Keychain's, before
    or after the edit, since a Claude Code that found the Keychain locked
    keeps its rotated tokens and MCP logins there. With no item, the file is edited as on Linux.
  - A `remuda run` session's directory has an item of its own. The session
    starts from the item's copy (`Provider::read_copied`), its changes go
    back there (`Provider::update_copied`), and its item is deleted last
    (`Provider::forget_outside`); when that fails the session stays, for the
    next command to finish.
  - `live_file` is none while the item holds the login, so a login changed
    meanwhile is dated when remuda notices it.
  - Debug builds take another `security` from `REMUDA_TEST_SECURITY`, on any
    system.
- Identity: one account in one organization,
  `inferfolio::accounts::claude(accountUuid, organizationUuid)`:
  `<accountUuid>__<organizationUuid>`, or the bare `accountUuid` when no
  organization is named. An account on a personal plan that also holds a Team
  seat is two logins. Read from `oauthAccount` in `.claude.json`, which is a
  different file from the tokens and can lag them, hence `identify` calls the
  profile endpoint. A refresh's answer names `account` and `organization`; one
  naming the account alone answers for each of its logins
  (`ops::answers_for`), and the profile asked next tells them apart.
- Plan: on a `max` subscription, the plan `rateLimitTier` names
  (`inferfolio::plans::max_plan`: `_5x` is "max", `_20x` "ultra"). A Team
  login is its seat ("team premium"), never its tier's multiplier. Anything
  else is `subscriptionType` plus the tier's `Nx` suffix ("enterprise 5x"),
  or `subscriptionType` alone. No `subscriptionType` with the
  `default_claude_ai` tier is "free". A refresh reads the plan off the profile
  again ([refresh.md](../features/refresh.md)), since Claude Code never does.
- OAuth (from Claude Code 2.1.322): client id `9d1c250a-e61b-44d9-88ed-5944d1962f5e`,
  authorize at `claude.com/cai/oauth/authorize`, token at
  `platform.claude.com/v1/oauth/token` (JSON body), profile at
  `api.anthropic.com/api/oauth/profile`. Sign-in redirects to
  `http://localhost:<port>/callback` on a free port, and the browser is then
  sent on to `platform.claude.com/oauth/code/success?app=claude-code`; pasting
  redirects to `platform.claude.com/oauth/code/callback`, which shows a
  `code#state`. Both keep `code=true` in the authorize URL, and the token
  request repeats the `redirect_uri` used.
- A banked usage-limit reset is spent by asking
  `api.anthropic.com/api/oauth/usage?cedar_ember=1` which grant it would accept
  (`next_grant_id` while it is usable and of the kind asked, else any usable
  one of that kind, never one whose `percent_used` puts every limit it clears
  at 0%, which claude.ai greys out too; a grant's kind is Claude Code's,
  `grant_kind`: `gives_back_weekly` is `fable` whatever `type` says, then
  `type`, then `clears`). When that answers 429 (`UsageRateLimited`), the grant
  is the one TokenGauge's snapshot names for the kind asked
  (`gauge::known_grant`, `redeem_grant`). A reset that got no answer in the last
  hour is finished first, under its own `request_id` and with neither asked
  (`unanswered`,
  [DEC-20261224-6b2985](../decisions/DEC-20261224-6b2985-reset-names-its-grant.md)).
  Spending is POSTing
  `{program: "cedar_ember", grant_id, request_id}` to
  `/api/organizations/<organizationUuid>/reset_rate_limits`. Both requests send Claude
  Code's own user agent, `claude-cli/2.1.304 (external, cli)`, as TokenGauge does: the endpoint
  offers the grants to no other client (`ineligible_reason: "surface"`).
  `redeem_reset_with_details` returns the selected grant's kind and window
  keys, account digest and available pre-reset percentages for the log when
  Claude returns `reset` or `applied`. `redeem_reset` still returns the message.
  A reset that got no answer (no response, a 5xx, a 408, `unavailable` or an
  unknown result) keeps its `request_id` for an hour, so asking again cannot
  spend a second one. The ids are held in memory, one per organization and grant.
- A login builds `oauthAccount` from the profile the way Claude Code does
  (`oauth_account_from_profile`) and maps `organization_type` onto
  `subscriptionType`.
- `install(entry, outgoing)` checks both files are JSON objects before
  writing either, then edits `.claude.json`, then `.credentials.json`. Each
  edit is a compare-and-swap on the file's content (`fsx::update_json`), so
  nothing Claude Code saved meanwhile is reverted, and the credentials are
  written only while `claudeAiOauth` is still `outgoing`, the login the switch
  synced; otherwise nothing is written (`fsx::Changed`) and `.claude.json` is
  put back. Codex's `install` holds `auth.json` to the same check.

## Codex

- File: `auth.json` under `CODEX_HOME`, else `~/.codex`. The whole file is the
  login. Only ChatGPT sign-ins (a file with OAuth tokens) count as live; an API
  key or personal access token is reported by `foreign_login`, so a switch
  asks for `--discard` before replacing it.
- Identity: the seat, one person in one workspace: the access token's
  `chatgpt_account_user_id` claim, else the id token's `chatgpt_user_id` and
  `chatgpt_account_id` joined with `__`. Not `tokens.account_id`, which names
  only the workspace and is shared by every seat of a Team plan (it stays in
  the file, as Codex needs it). Read from the tokens themselves, so `identify`
  needs no network. Email from the id token.
- `lock_live` takes `auth.json.lock`, the lock TokenGauge refreshes the live
  file under.
- Expiry: the access token's `exp` claim. Plan: `chatgpt_plan_type` claim.
- OAuth (from codex-cli 0.167.0): client id `app_EMoamEEZ73f0CkXaXp7hrann`,
  issuer `auth.openai.com`. Sign-in is PKCE with a callback to
  `localhost:1455/auth/callback`; the code exchange is form-encoded. With
  `paste` (or over SSH, or on Linux with no display) it is `codex login --device-auth`
  instead: `CodexDevice` posts the client id to
  `/api/accounts/deviceauth/usercode` (a 404 there means the server has no
  device login, and the error says to sign in by callback), shows
  `/codex/device` and the user code, polls `/api/accounts/deviceauth/token` (403 and 404 mean not yet) for up
  to 15 minutes, and exchanges the `authorization_code` it answers with the
  `code_verifier` it sends along, against the redirect
  `<issuer>/deviceauth/callback`. Refresh is
  a JSON body with scope `openid profile email`, keeping any token the answer
  leaves out, and stamps `last_refresh`.
- A sign-in listens on 127.0.0.1:1455 and, when the machine has it, [::1]:1455
  (the redirect says `localhost`), for up to 10 minutes. The port is taken
  when either is, so another process on [::1] cannot get the callback. A port
  an attempt being cancelled still holds gets two seconds to free up. It reads each
  connection's request line with a 2 s timeout and an 8 KiB cap, drops what it
  cannot read, answers other paths with a 404 and a callback with another
  state with a 400, and keeps waiting; only a callback with this attempt's
  state ends it, as a code or a refusal. It can be cancelled from another
  thread (the page's cancel button).

## Grok

- File: `auth.json` under `GROK_HOME`, else `~/.grok`, or `GROK_AUTH_PATH`
  itself. An object keyed by `<issuer>::<client id>`; the login is the entry
  whose key starts `https://auth.x.ai::` and has a `key`. The whole file is
  stored; `install` replaces only the `auth.x.ai::` entries, refusing when
  any of them differs from the outgoing login, so an API key under another scope survives a switch. An entry under any other scope with a `key` and no OIDC entry is an
  API key, reported by `foreign_login`.
- Identity: the access token's own `sub`. Email from the entry. Expiry: the
  token's `exp`.
- `lock_live` takes `auth.json.lock`, the flock the CLI refreshes under.
- Runs in a directory of its own through `GROK_HOME`, with what it leaves out
  in [run.md](../features/run.md#the-sessions-directory). The CLI reads a
  changed `auth.json` on its next call, so a switch waits for no session.
- OAuth (xai-org/grok-build, `xai-grok-login`): issuer `auth.x.ai`, client id
  `b1a00492-073a-47ea-816f-4c329264a828`. Refresh is a form POST to
  `/oauth2/token`; the refresh token rotates and is single use. Sign-in is a
  device code (`/oauth2/device/code`), and the stored file is built the way
  the CLI writes one.

## Kimi Code

- File: `credentials/kimi-code.json` under `KIMI_CODE_HOME`, else
  `~/.kimi-code`, stored whole. A signed-out CLI keeps the file with its tokens
  emptied, which reads as signed out. `expires_at` is epoch seconds, possibly
  fractional.
- Identity: the file names nobody, so `identify` asks
  `api.kimi.com/coding/v1/me` and `live_identity` is always none. A live login
  whose tokens match no stored one and that `/me` cannot name may be any of
  them, so `sync_live` fails for it, which reads as unreadable: `refresh` and
  `rm` skip the CLI rather than treat its own login as inactive. `refresh`
  names the account through `/me` too.
- OAuth (MoonshotAI/kimi-code, `packages/oauth`): host `auth.kimi.com`, client
  id `17e5f671-d194-4dfb-9706-5516cb48c098`. Every call carries the CLI's
  `X-Msh-*` device headers with the CLI's own `device_id`, never a new one.
  Refresh is a form POST to `/api/oauth/token` and rotates; sign-in is a device
  code (`/api/oauth/device_authorization`).
- The CLI's refresh lock is a lock directory (`oauth/kimi-code.lock`), not a
  flock, so `lock_live` takes nothing; the switch's compare-and-swap is what
  guards it.

## Cursor

- File: `cursor-agent`'s `auth.json` under `$XDG_CONFIG_HOME/cursor`, which
  `CURSOR_CONFIG_DIR` does not move (it moves cursor-agent's settings only):
  `{accessToken, refreshToken, apiKey}`, stored
  whole. A file with only an `apiKey` is a foreign login.
- On macOS cursor-agent keeps each token in a login Keychain item of its own,
  for the account `cursor-user`: `cursor-access-token`, `cursor-refresh-token`
  and `cursor-api-key`, each holding the bare token, unless
  `AGENT_CLI_CREDENTIAL_STORE=file` sends them to `~/.cursor/auth.json`.
  remuda reads the first two as `{accessToken, refreshToken}`, the stored
  shape, and switches them through `security -i` as for Claude Code: the
  refresh token first, then the access token, after comparing both with the
  login the switch synced. When a write fails, whichever item changed is
  put back, so the items never hold two logins' tokens unsaid. A sign-out
  whose refresh token cannot be deleted puts the access token back, so it can
  be tried again. A sign-out deletes both; an API key stays. A token that `security`
  would print back as hex is refused before anything is written.
- Codex, Grok and Kimi keep the same files on macOS. Codex can be told to use
  the Keychain (`cli_auth_credentials_store = "keyring"` or `"auto"`), which
  remuda does not read: it then sees no Codex login.
- Identity: the user id after the `|` in the access token's `sub`.
- cursor-agent is closed source. Refresh is a JSON POST to
  `api2.cursor.sh/oauth/token` with client id `KbZUR41cY7W6zRSdpSUJ7I7mLYBKOCmB`;
  it usually returns only an access token, and a session Cursor will not renew
  answers 200 with `shouldLogout`, which is a refused refresh. Sign-in opens
  `cursor.com/loginDeepControl` with a PKCE challenge and a uuid and polls
  `api2.cursor.sh/auth/poll` until it returns the tokens.

## Antigravity

Antigravity's CLI is `agy`; the id is TokenGauge's, `antigravity`
([decision](../decisions/DEC-20261225-2e549a-antigravity-goes-through-agy.md)).

- One Google login, the same JSON in two places: `{token: {access_token,
  token_type, refresh_token, expiry}, auth_method, unified, id_token_email,
  tier_display_name}`, stored whole. `agy` reads the system keyring first and
  copies what it finds to
  `~/.gemini/antigravity-cli/antigravity-oauth-token-unified`.
- `agy` trusts neither without an empty marker file:
  `~/.gemini/antigravity-unified-session` for the keyring, and the token file's
  own name with `-session` for the file. A switch writes both copies and both
  markers. remuda takes a copy without its marker for no login, as `agy` does.
  When the keyring refuses, both copies and the file's marker go back as they
  were, except where `agy` has saved another login meanwhile.
- The keyring item is go-keyring's: service `gemini`, username
  `antigravity-unified`. On Linux remuda reaches it with `secret-tool`, the
  login on stdin. A desktop session without `secret-tool` refuses to switch,
  since `agy` would go on with the keyring's login. With a session bus and no
  keyring behind it, `agy` uses the file, and so does remuda, unless the
  keyring's marker is there: a login may then be waiting in it, so a switch and
  a sign-out refuse.
- On macOS the item is go-keyring's `go-keyring-base64:` form in the login
  Keychain. That comes from the library `agy` links, and has not been tried on
  a Mac.
- With `SSH_CONNECTION`, `SSH_CLIENT` or `SSH_TTY` set, `agy` leaves the keyring
  alone. remuda follows the same rule, so both name the same live login in any
  one session.
- A file from an older `agy` (`antigravity-oauth-token`) is a foreign login.
- Identity: the address in `id_token_email`, lower case, since the tokens are
  opaque. `agy` saves it in one write with the tokens, so the two cannot be out
  of step. A login without one is asked for at Google's `userinfo`.
- Google's refresh token stays the same when it is used, so the login is
  portable. `agy` keeps a client secret for its token requests, and remuda does
  not carry it: `refresh` writes the login, marked expired, to a private
  temporary home, runs `agy --no-server usage` there, and takes the renewed
  login from the file. Its updater is off, because the run is ended as soon as
  the login is saved.
- A shell in a process group of its own (`WATCH`) watches over each such home
  through a pipe. When remuda is killed the pipe closes, and the shell stops
  `agy` and removes the home with the login in it, after SIGKILL too.
- An `agy` already running keeps its account in memory and renews that one. It
  does not write over a login switched under it, so no switch waits for it.

## API keys

`ApiKey` ([apikey.rs](../../crates/remuda-core/src/apikey.rs)) is GLM, opencode Go, DeepSeek,
MiniMax, OpenRouter and Copilot. A credential is `{"key": ...}`, plus the
fields its sign-in asks for, filed under `key-` and the first 16 hex digits of
the key's SHA-256: there is no account to confirm, and the key itself never
reaches a sidecar. `renews` is false, so `refresh` skips them. Sign-in opens
the key page and takes the pasted key (`asks_for`: "the API key", Copilot's
"the GitHub token").

Each reads its `envs` first, in the CLI's order, and `install` refuses while
one is set, since it would win; `remuda env` exports `export` (and unsets the
variables read before it). Then `slots`, the entries of opencode's store a key
is read from, in order: the first holding a key is the live login.

| Provider | Variables (`remuda env` sets) | opencode slots | Stored beside `key` |
| --- | --- | --- | --- |
| `glm` | `Z_AI_API_KEY`, `ZAI_API_TOKEN` | none | |
| `opencode` | `OPENCODE_API_KEY`, `OPENCODE_GO_API_KEY` | `opencode-go` | |
| `deepseek` | `DEEPSEEK_API_KEY` | `deepseek` | |
| `minimax` | `MINIMAX_API_KEY`, with `MINIMAX_REGION` | `minimax`, `minimax-cn`, `minimax-coding-plan`, `minimax-cn-coding-plan` | `region`: `global` or `cn` |
| `openrouter` | `OPENROUTER_API_KEY`, `OPENROUTER_KEY` | none | `management`, optional |
| `copilot` | `COPILOT_QUOTA_TOKEN`, `COPILOT_GITHUB_TOKEN`, `GH_TOKEN` (set), `GITHUB_TOKEN`, then `gh auth token` | none | |

- A provider with no slots (GLM, OpenRouter, Copilot) is switched by the
  shell alone: `install` refuses and points at `remuda env`. Copilot also
  reads the token the GitHub CLI prints (`gh auth token --hostname github.com`,
  which may keep it in the system keyring, given 3 s as TokenGauge gives it,
  after which it reads as no token), and never writes it back.
- OpenRouter's `management` key is the only way to its account balance. The
  shell's login carries `OPENROUTER_MANAGEMENT_KEY`, else
  `OPENROUTER_PROVISIONING_KEY`, into the credential; `remuda env` exports it as `OPENROUTER_MANAGEMENT_KEY`, or unsets that and
  `OPENROUTER_PROVISIONING_KEY` for a login with none.
- MiniMax's `region` says which host a key answers on. The environment's
  region is `MINIMAX_REGION` (`cn`, else global); a slot's is its name
  (`minimax-cn*` is China). `remuda env` exports it beside the key. A switch
  writes into the region's slot holding a key, else the region's counterpart of
  the live slot (coding plan or pay-as-you-go, `minimax_slot`); moving across
  regions empties the live slot, whose key the switch has stored by then. It
  refuses rather than overwrite a slot holding a login that is not the live
  one, or leave another key read ahead of the new one.
- Which opencode store depends on the database (`paths::opencode_db`:
  `opencode.db` in `$XDG_DATA_HOME/opencode`, or `OPENCODE_DB`). Once its
  `migration` table holds `*_import_legacy_credentials`, opencode 2 has copied
  `auth.json` into table `credential` and reads only that, so remuda does too:
  per slot (an `integration_id`), the row opencode selects (`active` first,
  then newest `time_created`, then `id`), `{"type": "key", "key": ...}`.
  `install` runs in one immediate transaction, compared on the live key it
  replaces: a row already holding the key is activated, else the live key's
  row is rekeyed in place, else a new `cred_` row goes in front of what the
  slot held (an OAuth login, another key), which stays; a MiniMax move deletes
  the live key's rows in the region it leaves. Before that migration, or with
  no database, the store is `auth.json` in the data directory
  (`paths::opencode_auth`, wherever `OPENCODE_DB` points), whose slot alone is
  rewritten.
- None of DeepSeek, MiniMax, OpenRouter and Copilot is reached through the
  proxy (`formats` is empty).

## Sign-in by device code

[device.rs](../../crates/remuda-core/src/device.rs) is RFC 8628 for Grok and Kimi: ask for a
device code, hand the verification URL to the browser, poll the token endpoint
at the interval given (slower on `slow_down`) until it answers, the user
refuses, the code expires, or the page cancels. A request that fails, a
success whose body is cut off, or a
429 or 5xx answer whose body carries no RFC 8628 error, is tried again at the
next poll, since the user may already have approved; the third in a row ends
the sign-in, and a pending or `slow_down` answer, even on a 429, starts the
count over. Codex's and Cursor's polls count every 429 or 5xx, and a cut-off
success, the same way; a cancel that lands during Codex's approving poll skips
its token exchange. Nothing listens locally, so
the browser can be on another machine. Codex's device sign-in is not RFC 8628
and lives in `codex.rs`; it shares `device::pause`, the sleep a cancel cuts
short. A sign-in whose address does not carry the code to type hands it over
as `PendingLogin::user_code`, which the prompt and the page show.

## Sources

- [crates/remuda-core/src/provider.rs](../../crates/remuda-core/src/provider.rs)
- [crates/remuda-core/src/claude.rs](../../crates/remuda-core/src/claude.rs)
- [crates/remuda-core/src/securestorage.rs](../../crates/remuda-core/src/securestorage.rs)
- [crates/remuda-core/src/keychain.rs](../../crates/remuda-core/src/keychain.rs)
- [crates/remuda-core/src/codex.rs](../../crates/remuda-core/src/codex.rs)
- [crates/remuda-core/src/grok.rs](../../crates/remuda-core/src/grok.rs)
- [crates/remuda-core/src/kimi.rs](../../crates/remuda-core/src/kimi.rs)
- [crates/remuda-core/src/cursor.rs](../../crates/remuda-core/src/cursor.rs)
- [crates/remuda-core/src/antigravity.rs](../../crates/remuda-core/src/antigravity.rs)
- [crates/remuda-core/src/keyring.rs](../../crates/remuda-core/src/keyring.rs)
- [crates/remuda-core/src/apikey.rs](../../crates/remuda-core/src/apikey.rs)
- [crates/remuda-core/src/device.rs](../../crates/remuda-core/src/device.rs)
- [crates/remuda-core/src/pkce.rs](../../crates/remuda-core/src/pkce.rs)
- [crates/remuda-core/src/oauth.rs](../../crates/remuda-core/src/oauth.rs)
- [crates/remuda-core/src/paths.rs](../../crates/remuda-core/src/paths.rs)
