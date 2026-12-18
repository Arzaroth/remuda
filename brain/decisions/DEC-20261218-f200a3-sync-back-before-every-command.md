# DEC-20261218-f200a3 Sync back before every command

**Kind** Rule

**Status** active

**Who** The maintainer committed it with the first store in cb5a02e and documented it in 7db12c0. The commits do not say who first proposed it.

**When** 2026-09-25

**What** Commands that use credentials first copy the live tokens into the stored credential they belong to.

**Why** A CLI rotates the refresh token of the account it is signed into. The stored copy then holds a refresh token the server has already spent, and switching back to it would fail.

**Where** `crates/remuda-core/src/ops.rs#sync_live` `crates/remuda-core/src/ops.rs#sync_live_files` `src/commands.rs#sync_all`

**Tests** `crates/remuda-core/src/ops.rs#a_rotated_live_token_is_copied_back_once_the_account_is_confirmed` proves the rotated token reaches the store. `crates/remuda-core/src/ops.rs#a_changed_profile_travels_back_with_the_tokens` covers the profile.

**Evidence** Retired register entry 'Sync back before every command' (7db12c0, 2026-09-28). `sync_live` first appears in cb5a02e on 2026-09-25.

**Revisit** If a supported CLI stops rotating refresh tokens or exposes a hook for token changes.
