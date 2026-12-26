# DEC-20261226-728f70 Renew the active login in place

**Kind** ADR

**Status** active

**Who** The maintainer approved same-account renewal. Codex chose to bind the pending login to the account and capture time and retain the existing session guards.

**When** 2026-12-26

**What** Both entry points check the name before browser interaction and recheck after sync under the store lock. A confirmed active match installs over the exact live credential read under the provider lock. Only an inactive replacement may change account with explicit force. Library saves without a prior target remain create-only unless forced. Add Account rejects a newly occupied name. Active Codex sign-in records the outgoing and replacement pair before saving, so sync preserves the replacement if installation fails.

**Why** Saving only to the store left the CLI and proxy spending dead credentials. A replacement during browser interaction must not switch a CLI or recreate a removed login.

**Where** `crates/remuda-core/src/capture.rs#LoginTarget.save` `crates/remuda-core/src/ops.rs#sync_live_read` `src/commands.rs#login` `src/main.rs#Cmd` `src/serve.rs#Pending` `web/src/components/Group.tsx` `web/src/components/AddAccount.tsx` `crates/remuda-core/src/capture.rs#persist_login` `crates/remuda-core/src/capture.rs#save_login_if` `crates/remuda-core/src/ops.rs#mark_rotation`

**Tests** `src/commands.rs#signing_in_updates_only_the_matching_active_account` `src/commands.rs#a_changed_target_stops_sign_in_even_with_force` `src/serve.rs#a_sign_in_runs_in_two_calls` `crates/remuda-core/src/capture.rs#library_saves_are_create_only_without_force` `crates/remuda-core/src/capture.rs#failed_codex_install_keeps_equal_expiry_tokens_through_sync`

**Evidence** The maintainer approved the remote sign-in plan on 2026-12-26 after the single-login reproduction.

**Revisit** When a provider supports live session replacement without a file write.

**Alternatives** Signing out and switching back requires manual recovery and risks losing a concurrent rotation.

**Consequences** An unconfirmed live match or busy session blocks replacement. A failed install leaves the new tokens stored and set aside.
