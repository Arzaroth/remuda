# DEC-20261218-22e551 Only debug builds take a test endpoint

**Kind** Rule

**Status** active

**Who** The maintainer committed it in 414a80b and documented it in 136e530. Later providers followed the same pattern. The commits do not say who first proposed it.

**When** 2026-09-28

**What** Each provider's API constructor reads a `REMUDA_TEST_*` endpoint variable only under `#[cfg(debug_assertions)]`. The released binary is built with `--release` and has no such variable.

**Why** Nothing may redirect a token request, because a request carries a refresh token, but the end-to-end tests need the built binary to talk to a mock.

**Where** `crates/remuda-core/src/claude.rs#Api.claude` `crates/remuda-core/src/codex.rs#Api.openai` `crates/remuda-core/src/cursor.rs#Api.cursor` `crates/remuda-core/src/kimi.rs#Api.kimi` `crates/remuda-core/src/grok.rs#Api.xai` `crates/remuda-core/src/apikey.rs#gh_token` `crates/remuda-core/src/keychain.rs#tool`

**Tests** `tests/cli.rs` drives the debug binary against mock endpoints through these variables. `.github/workflows/release.yml` builds releases in release mode.

**Evidence** Retired register entry of the same name (136e530, 2026-09-28) naming `REMUDA_TEST_CLAUDE_API` and `REMUDA_TEST_OPENAI_API`. Commit 414a80b introduced them.

**Revisit** If a release build ever needs a configurable endpoint, for example for a self-hosted gateway.
