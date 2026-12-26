# Overview

The `remuda` binary connects two independent libraries. [remuda-core](../../crates/remuda-core/README.md)
owns login storage and changes to live credentials. [remuda-proxy](../../crates/remuda-proxy/README.md)
forwards requests using the read-only interface its host provides.
[Remuda's adapters](../../src/proxy/providers.rs) choose formats, endpoints and
headers. Neither library depends on the other. The CLI, web page, scheduling,
project permissions and service management stay in the application.

Every command reads the CLI's
files, the store, or both, does its work under the store lock, and exits.
`serve` is the only long-running mode; `remuda-serve.service` can keep it
running.

## Modules

| Module | Role |
| --- | --- |
| `main.rs` | Argument parsing (clap) and wiring: builds the providers, takes the lock, dispatches |
| `browser.rs` | Opening a URL through a redirect file, in the browser and window `[login]` names (private, the login's own profile, normal) |
| `callback.rs` | The local port a browser calls back to at the end of a sign-in (Codex, Claude) |
| `commands.rs` | One function per command, writing to a `Write` so tests can read the output; name resolution |
| `capture.rs` | Import a live login or save a completed sign-in |
| `process.rs` | Check for running CLI sessions before changing credentials |
| `switches.rs` | Keep the most recent switch time for each provider |
| `ops.rs` | The two operations everything rests on: `sync_live` and `switch`, plus `refresh_entry` |
| `provider.rs` | The `Provider` and `PendingLogin` traits |
| `claude.rs`, `codex.rs` | The two providers, including their OAuth clients |
| `securestorage.rs`, `keychain.rs` | Where Claude Code's login lives: its file, or the macOS login Keychain through `security` |
| `store.rs` | The credential store: entries, sidecars, rename, remove, the lock |
| `serve.rs` | The local page and its JSON API; the page is built from `web/` by `build.rs` |
| `serve/remote.rs`, `remote/` | Remote access to the page: who is let in, the password and sessions, the listeners beyond loopback, its settings |
| `interfaces.rs` | The machine's own addresses and their interfaces |
| `served.rs` | The files a running page announces itself in, and finding it again for `open` |
| `units.rs` | The systemd units the binary carries, rewriting installed ones after an update, and whether one is enabled; `Manager` for systemd or launchd |
| `launchd.rs` | The LaunchAgents on macOS: their plists, `launchctl`, and installing them |
| `pidstart.rs` | When a process started, from `/proc` or `proc_pidinfo` |
| `doctor.rs` | The vitals `remuda doctor` prints and the page's Status shows |
| `http.rs` | The page's HTTP listener: bounded reads, checks before bodies, a connection limit, the event stream |
| `src/routing/` | Project discovery, identity grants, quota ranking and launch checks shared by the page, CLI and scoped proxy |
| `src/shims.rs` | Optional PATH links and lookup of the real CLI beyond dispatchers |
| `src/proxy/` | Remuda's provider adapter, settings, client keys and firewall controls |
| `crates/remuda-proxy/` | The listener, model routing, translation, forwarding and usage callbacks |
| `oauth.rs` | The HTTP client and token requests both providers share |
| `dirs.rs` | The directories interactive commands used, for the scheduled refresh to check |
| `runs.rs` | The last scheduled refresh's record, for the page |
| `attribution.rs` | The ledger lines that say which login each CLI spent, for TokenGauge |
| `artifacts.rs` | Claude Code's artifact hook: which account owns which artifact, and the switch there and back for a session that asked for it |
| `gauge.rs` | Reads TokenGauge's usage snapshot and checks for fresh named Codex quota |
| `recovery.rs` | Validates local Codex rejection evidence and records early renewal attempts |
| `usage.rs` | The Usage tab's data: TokenGauge's spend export, and the proxy's requests summed |
| `value.rs` | The Usage tab's Value view: each login's weeks from TokenGauge's window history, against its spend |
| `child.rs` | Running another program with a deadline, reading its output to an end |
| `fsx.rs` | Atomic 0600 writes, compare-and-swap JSON edits, the file lock, timestamps |
| `auto.rs` | Auto mode's decision: schedules, tiers, reservations, the score |
| `config.rs` | `config.toml`: read, checked, written around its comments |
| `paths.rs` | Core resolves CLI and store paths. The application adds service, configuration and TokenGauge paths |
| `pkce.rs` | PKCE verifier/state generation and the S256 challenge |
| `project.rs` | The selvedge project declaration and the release-contract tests |

## How a command flows

[Routing](../features/routing.md) has two earlier entry points. A preview
reads the inputs without syncing or launching. A managed run selects under
the store lock before it syncs and verifies the session login. For ordinary
store commands the sequence is as follows.

1. `main` builds `Claude` and `Codex` and resolves the name (`commands::resolve`)
   or the `-p` flag (`commands::find`) to one provider.
2. A missing store stops every command that works on one (`Cmd::needs_store`)
   except `import`, `login` and interactive `watch`, which can create it (0700) through the
   directories record and the lock. Then it
   takes `<store>/.lock` (except `login`, which takes it only to save, and
   `completions`/`--update`/`open`, which need no store). Plain `remuda`
   needs none either: without one it prints how to start one.
3. `ops::sync_live` copies the live login back into its credential, and reports
   the live state: signed out, stored (and whether that was confirmed), or
   unstored.
4. The command runs against that state and prints one line of outcome.

Output is written to a `&mut dyn Write` everywhere below `main`, which is how the
page reuses the same functions and how tests capture what a user would read.

## Sources

- [Credential library](../../crates/remuda-core/src/lib.rs)
- [Capturing logins](../../crates/remuda-core/src/capture.rs)
- [Session checks](../../crates/remuda-core/src/process.rs)
- [src/browser.rs](../../src/browser.rs)
- [crates/remuda-core/src/callback.rs](../../crates/remuda-core/src/callback.rs)
- [src/main.rs](../../src/main.rs)
- [Early recovery and unit tests](../../src/recovery.rs)
- [Scheduled recovery tests](../../tests/cli.rs)
- [src/commands.rs](../../src/commands.rs)
- [crates/remuda-core/src/ops.rs](../../crates/remuda-core/src/ops.rs)
- [crates/remuda-core/src/provider.rs](../../crates/remuda-core/src/provider.rs)
