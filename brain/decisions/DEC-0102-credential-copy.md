# DEC-0102 Copy credentials when switching accounts

**Kind** ADR

**Status** active

**Who** The maintainer committed the rule with the first store and switch in cb5a02e and recorded its reasoning in the retired register in 7db12c0. The commits do not say who first proposed it. Codex recorded the surviving evidence on 2026-12-18.

**When** 2026-09-25

**What** A switch writes the stored login into the CLI's own file. The store never links the CLI's file to a stored copy.

**Why** A symlink from the CLI's file into the store looks simpler but breaks silently: a CLI that saves through a temporary file and a rename replaces the symlink with a plain file, and from then on the store stops following it.

**Where** `crates/remuda-core/src/ops.rs#switch_when` `crates/remuda-core/src/claude.rs#install` `crates/remuda-core/src/codex.rs#install` `crates/remuda-core/src/store.rs#Store.save`

**Tests** `crates/remuda-core/src/ops.rs#switching_swaps_the_login_and_the_account_and_keeps_everything_else` checks that a switch writes the login into the CLI's files. `tests/cli.rs#two_accounts_imported_switched_and_removed` drives the built binary through a switch. `crates/remuda-core/tests/credentials.rs` saves and reopens a login through the library.

**Evidence** Retired register entry 'Copy credentials, never symlink them', added in 7db12c0 on 2026-09-28. The copy approach is in the first switching commit cb5a02e on 2026-09-25.

**Revisit** When supported clients expose a stable credential storage interface.

**Alternatives** A symlink into the credential store stops tracking changes once the CLI replaces its file by rename.

**Consequences** The active login and the stored copy must be synchronized explicitly, which is why every command syncs back first.
