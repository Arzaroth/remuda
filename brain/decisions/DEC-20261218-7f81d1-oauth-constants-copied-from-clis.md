# DEC-20261218-7f81d1 OAuth constants are copied from the installed CLIs

**Kind** Rule

**Status** active

**Who** The maintainer committed the constants with each provider and documented the rule in 7db12c0. `MIRRORS` and the doctor comparison came in ca0d305. The commits do not say who first proposed it.

**When** 2026-09-28

**What** Client ids, endpoints and scopes are read out of the CLI binaries and pinned in one place per provider. Each provider's `MIRRORS` names that release, and `remuda doctor` compares the installed CLI with it.

**Why** These values are not a public API, so a CLI release that moves them must be one edit, and a user must be able to see that their CLI has moved on.

**Where** `crates/remuda-core/src/claude.rs#MIRRORS` `crates/remuda-core/src/codex.rs#MIRRORS` `crates/remuda-core/src/provider.rs#Provider.mirrors` `src/doctor.rs#versions`

**Tests** `src/doctor.rs#the_installed_cli_is_compared_with_the_release_sign_in_was_read_from`

**Evidence** Retired register entry of the same name (7db12c0, 2026-09-28), naming Claude Code 2.1.322 and codex-cli 0.167.0 as the current sources. `MIRRORS` was added in ca0d305 on 2026-11-02.

**Revisit** Whenever doctor reports a newer CLI than `MIRRORS`.
