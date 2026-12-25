# remuda

Keeps several Claude Code, Codex, Grok, Kimi, Cursor and Antigravity logins, and GLM,
opencode Go, DeepSeek, MiniMax, OpenRouter and Copilot API keys, and switches
the one each CLI uses.
Start with `brain/BRAIN.md` to find how anything works.

## The brain

`brain/` is the committed knowledge base: architecture, features, decisions,
glossary. It exists so the tool can be understood without reading the source.
Navigate it through `brain/BRAIN.md` and the two `index.md` files rather than
grepping the tree; the `brain` skill has the full routine.

- Keep it true to the code. A change that makes a brain doc wrong fixes that
  doc in the same branch.
- The code wins: if the brain disagrees with reality, correct the brain.

## Credentials are other people's files

remuda writes into Claude Code's and Codex's own credential files. These rules
follow, and each has tests:

- A switch changes the login's keys and nothing else (`claudeAiOauth`,
  `oauthAccount`; Codex's `auth.json` whole). Never rewrite a file from a
  reconstructed object.
- Never lose a refresh token: sync the live login back before anything reads
  the store, respect `[refresh] active_after` for expiry and the
  [verified Codex rejection exception](brain/decisions/DEC-20261220-e78c45-codex-early-rejection.md),
  never file tokens under a
  credential whose account was not confirmed (`Provider::identify`, never the
  CLI's files alone), never drop tokens a refresh already rotated.
- Never put a token, state or verifier on a command line; open the browser
  through a private file.
- opencode 2 reads its logins from `opencode.db` once it has imported
  `auth.json`, so a switch there goes into the row opencode selects, in one
  transaction, and never touches another integration's row. The one
  exception is MiniMax moving regions, which deletes the live key's rows in
  the region it leaves (or the live entry in `auth.json`), since that key is
  stored by then; it never overwrites a slot holding another login.
- Copilot reads the GitHub CLI's token through `gh auth token` and never
  writes it: a switch is `remuda env`.

Tests never touch the developer's real files or the network: providers are
built with `::at(dir, Api::local(url))`, and `tests/cli.rs` points the binary
at a mock through `REMUDA_TEST_CLAUDE_API`, `REMUDA_TEST_OPENAI_API`,
`REMUDA_TEST_XAI_API`, `REMUDA_TEST_KIMI_API`, `REMUDA_TEST_CURSOR_API` and
`REMUDA_TEST_GOOGLE_API`, at a stand-in `agy` through `REMUDA_TEST_AGY` and
`secret-tool` through `REMUDA_TEST_SECRET_TOOL`,
at a stand-in `gh` through `REMUDA_TEST_GH`, and at a stand-in `security`
(the macOS Keychain) through `REMUDA_TEST_SECURITY` and a stand-in `launchctl`
through `REMUDA_TEST_LAUNCHCTL`, and at a stand-in `systemctl` (the desktop session a service asks for its display) through `REMUDA_TEST_SYSTEMCTL`, which exist in debug builds only. A release build has no way to redirect an OAuth
endpoint; keep it that way. The suite must pass with no network and an empty
`HOME`; `brain/architecture/testing.md` has the command. Manual smoke tests use
`REMUDA_STORE` pointed at a scratch directory.

## The store is a contract

TokenGauge (ADR 0003) reads `<store>/<provider>/<name>.json` and the sidecar keys
`accountId`, `email`, `label`, `credsDigest` (lowercase hex SHA-256 of the
credential file's bytes), `oauthAccount`'s `seatTier` and `userRateLimitTier`
(which say which Team seat a login holds), and how each provider's `accountId` is derived: an
API key's is `key-` and 16 hex digits of its SHA-256, which TokenGauge
computes for the live key too. The fields stored beside an API key (MiniMax's
`region`, OpenRouter's `management`) are part of the same contract, for
TokenGauge's store readers of those providers. Changing any of them changes
that ADR too.

## Conventions

- `CHANGELOG.md` `[Unreleased]` gets an entry with every user-facing change; it
  becomes the GitHub release notes.
- Before finishing: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`,
  `cargo test`. After a change under `web/` (the page's source), also
  `pnpm test` and `pnpm build` there. `build.rs` builds the page into the
  binary, so compiling needs `pnpm install` in `web/` first. CI also shellchecks `scripts/install.sh`,
  `scripts/release.sh` and the packaging scripts.
- `scripts/coverage.sh` ranks files by uncovered lines; `main.rs`'s process
  surface stays uncovered on purpose.
- Follow the [release skill](.claude/skills/release/SKILL.md). Prepare a
  version PR with release notes, wait for review and the release rehearsal,
  then tag the verified integration. The tag starts the build, signing,
  verification and publication jobs. The retired `scripts/release.sh`
  exits with an error and points to the release skill.
  The signing key's public half is
  `packaging/remuda.asc`; once it is committed a release without the
  `REMUDA_GPG_KEY` secret fails.
- The OAuth constants in `claude.rs` and `codex.rs` were read out of Claude Code
  2.1.322 and codex-cli 0.167.0 (each file's `MIRRORS`, which `remuda doctor`
  compares with the installed CLI). When a CLI release breaks sign-in or
  refresh, re-read them from the new binary (`strings` on it) rather than
  guessing, and bump `MIRRORS` with them.
  Grok's and Kimi's come from their open-source CLIs (xai-org/grok-build,
  MoonshotAI/kimi-code); Cursor's from the open-source clients that talk to
  it, since cursor-agent is closed. Antigravity has none here: `agy` itself
  signs in and renews.
