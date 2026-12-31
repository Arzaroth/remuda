# Roadmap

Features remuda may grow next. None is started; order is not priority.
Small fixes and chores go in [TODO.md](TODO.md). When a feature ships, its entry
leaves this file and a doc for it lands in `brain/features/`.

## More providers, at parity with TokenGauge

remuda keeps every provider TokenGauge reads but Muse.
DeepSeek, MiniMax, OpenRouter and Copilot are API keys
([brain/architecture/providers.md](brain/architecture/providers.md#api-keys));
OpenRouter's stored credential is the inference key, with the management key
beside it as an optional field. What is left:

- Muse: a Meta sign-in through OAuth with dynamic client registration, so
  there is no fixed client id to sign in with, and the shape of the file the
  CLI keeps its login in is not known yet.
- `remuda run` for Antigravity. `agy` has no variable that moves its files, and
  giving a session another `HOME` would move it for everything else too (git, ssh, the
  shell the agent runs).
- `remuda run` for Kimi and Cursor through each CLI's override variable
  (`KIMI_CODE_HOME`, `CURSOR_CONFIG_DIR`), so `remuda run kimi/work` works as
  it does for Claude Code, Codex and Grok
  ([brain/features/run.md](brain/features/run.md)), and an API key handed to
  its CLI in the environment.

## Proxy mesh

[One-hop proxy routing](brain/features/proxy.md#proxy-mesh) lets a machine
with all provider logins serve others. Each gateway can instead combine
several peers with its own local logins. Pairing is manual. Possible future
work includes session affinity and load balancing across independent peers.
Provider credential synchronization remains outside the mesh.

## Another machine: what is left

`remuda export` and `restore` set a machine up, but the logins whose refresh is
single use are still signed in by hand, one browser approval each:

- **A QR code beside each sign-in link** restore prints, to approve from a
  phone when the new machine has no browser.
- **Signing in unattended**: carry what only this machine has and the new one
  needs to sign in again on its own (a browser session kept per login, a
  password, a second factor), so restore needs no approval at all. Nothing is
  settled; a per-login browser profile is the first thing to measure (TODO).

## Banked resets: what is left

A Claude login's banked resets are in its details, and the page spends one
([brain/features/web-page.md](brain/features/web-page.md)). Still to come:

- **Codex**, which calls them rate limit reset credits (`/usage` in Codex: "View
  account usage or redeem an earned reset"), under
  `https://chatgpt.com/backend-api`. The endpoints were read out of codex-cli
  0.153.4 and get re-read from the binary when a release moves them.
  - Count: `GET /wham/usage` carries `rate_limit_reset_credits.available_count`.
  - List: `GET /wham/rate-limit-reset-credits`. Each credit has a `credit_id`,
    a `reset_type`, `granted_at` and `expires_at`, and a status (`available`,
    `redeeming`, `cooldown_active`).
  - Spend: `POST /wham/rate-limit-reset-credits/consume` with `credit_id` and a
    fresh `redeem_request_id`. The outcome is `reset`, `nothingToReset` or
    `alreadyRedeemed`, along with the windows it reset.

  The field names come from Codex's type names and want checking against a
  real answer before they are relied on. Listing comes from TokenGauge's
  snapshot, as Claude's does, which needs TokenGauge to report the credits (an
  ADR 0003 change); spending is remuda's own call, with the same rules as
  Claude's.
- **The CLI**: `remuda reset <name>`, which asks for confirmation unless given
  `--yes`, since a reset cannot be undone.
- **Auto mode** can weigh banked resets: a login with one about to expire is
  worth spending first.

## A management page

`remuda serve` grows from one page into a small management app, along the lines
of CLIProxyAPI's management center. The page already has a sidebar with an
overview, a page per CLI (its logins and its automation), the API proxy and
status, and a Log; still to come is a settings page for what remuda
gains on the way: the refresh timer, the hub's bind address and satellites.

The page is already written in Solid under `web/`, which Vite builds into the
one file the binary compiles in, so sections grow there as components.

The guards stay as they are (token, `Host`, `Origin`), and the page sends a
Content-Security-Policy that allows no outside origin.

## For fun on the page

Neither one shows a number the page lacks. Both use spend the page already
reads, and both are built from this description alone.

- **A year in 3D.** One block per day on a calendar laid flat, taller the more
  tokens that day used, that can be turned and zoomed. A flat view stays beside
  it, since a height is hard to read as a number.
- **A receipt.** The spend of a chosen range set out like a shop receipt, with a
  line per model and the total at the bottom, saved as an image on the viewer's
  own machine. It names no login unless asked to.

## Constraints every item keeps

The rules in [GUIDE.md](GUIDE.md) hold for all of the above: a switch changes
only the login's keys, the active (or in-use) login is never refreshed, and a
live login is synced back before anything reads the store. Auto-switching must
never drop an unstored live login the way `remuda use --discard` does.
