# DEC-20261218-fbe726 Auto mode waits for Codex sessions to end

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch feature/auto-mode (e1b0c2d, 579a96d), citing codex-cli 0.162.1's source. The commits do not say who first proposed it.

**When** 2026-10-21

**What** Auto mode switches Codex only while no `codex` process runs. Claude Code is switched while sessions are open.

**Why** Claude Code checks its credential file before each request and writes back only over the token it started from, so a switch reaches every open session. Codex never re-reads `auth.json` while it runs, fails on its next refresh when another account is there, and a refresh in flight writes the old account's tokens into the new file (codex-cli 0.162.1, `codex-rs/login/src/auth/manager.rs`).

**Where** `crates/remuda-core/src/process.rs#sessions_open` `crates/remuda-core/src/provider.rs#Provider.sessions` `crates/remuda-core/src/codex.rs#sessions`

**Tests** `crates/remuda-core/src/process.rs#only_a_cli_that_names_its_sessions_waits_for_them` `crates/remuda-core/src/process.rs#codex_sessions_are_found_by_name_release_binary_and_script`

**Evidence** Retired register entry of the same name, added in 579a96d on 2026-10-21. `sessions_open` first appears in e1b0c2d the same day.

**Revisit** If Codex starts re-reading `auth.json` while it runs.
