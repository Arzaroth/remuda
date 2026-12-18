# DEC-20261218-788b2d Swap only the login's keys

**Kind** Rule

**Status** active

**Who** The maintainer committed it with the first switch in cb5a02e and documented it in 7db12c0. The commits do not say who first proposed it.

**When** 2026-09-25

**What** For Claude Code a switch rewrites `claudeAiOauth` in `.credentials.json` and `oauthAccount` in `.claude.json` and keeps every other key, notably `mcpOAuth`. The account block is written first. Codex's `auth.json` holds nothing but the login, so it is replaced whole.

**Why** Keeping the other keys lets MCP server logins stay shared across accounts. Claude Code adopts a login when the credentials file changes, so writing the account block first means its UI already shows the right account by then.

**Where** `crates/remuda-core/src/claude.rs#install` `crates/remuda-core/src/codex.rs#install`

**Tests** `crates/remuda-core/src/ops.rs#switching_swaps_the_login_and_the_account_and_keeps_everything_else` `tests/cli.rs#a_mac_switches_the_keychain_item_and_keeps_its_mcp_tokens`

**Evidence** Retired register entry of the same name (7db12c0, 2026-09-28). `mcpOAuth` appears in the first unit tests, 6d5357f, on 2026-09-25.

**Revisit** If Claude Code moves the login out of `.credentials.json` or splits `mcpOAuth` per account.
