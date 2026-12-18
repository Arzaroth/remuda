# DEC-0102 Copy credentials when switching accounts

**Kind** ADR

**Status** active

**Who** Original decision maker unknown. Codex recorded the surviving evidence on 2026-12-18.

**When** unknown

**What** Write the stored credential to the CLI login file when switching accounts.

**Why** A CLI can replace its file by renaming a temporary file over it. That silently removes a symlink and breaks subsequent synchronization.

**Where** `crates/remuda-core/src/ops.rs` `crates/remuda-core/src/store.rs`

**Tests** `tests/cli.rs` `crates/remuda-core/tests/credentials.rs`

**Evidence** [Original credential storage decision](../decisions.md#copy-credentials-never-symlink-them)

**Revisit** When supported clients expose a stable credential storage interface.

**Alternatives** A symlink into the credential store stops tracking changes after replacement.

**Consequences** The active login and stored copy must be synchronized explicitly.
