# DEC-20261227-11b3c0 Claude page operations use a selected login directly

**Kind** ADR

**Status** active

**Supersedes** DEC-20261223-f84d6b

**Who** The maintainer requested direct API access for every Claude plan through Remuda without global switches. The agent chose versioned HTML patches, readback verification and a terminal confirmation for deletion.

**When** 2026-12-27

**What** Use the selected verified Claude login for Frame requests. Share the owner ledger with the native hook. Retire the switch opt-in. The hook advises on native calls and denies a possible duplicate publish. It never publishes during permission checks.

**Why** Changing the live account interrupts concurrent Claude Code sessions. The native tool refused an isolated Free login even though that login could access its own page directly.

**Where** `Cargo.toml` (reqwest query encoding) `src/artifacts.rs#hook` `src/artifacts.rs#owner_logins` `src/artifacts/page.rs#select` `src/artifacts/page/api.rs#deploy` `src/main.rs#hook` `src/doctor.rs#artifact_hook` `src/skill.md`

**Tests** `src/artifacts.rs#failed_legacy_archive_warns_before_rollback_and_can_be_retried` `src/doctor.rs#the_artifact_hook_is_checked_once_two_claude_logins_are_stored` `tests/cli.rs#help_prints_the_skill_and_each_command` `src/artifacts.rs#completed_legacy_restores_cannot_replay_after_rollback` `src/artifacts/page/tests.rs#failed_owner_save_keeps_the_listing_and_download` `src/artifacts/page/tests.rs#unverified_create_returns_only_a_validated_recovery_link` `src/artifacts.rs#pending_legacy_restores_survive_hook_writes_without_switching` `src/artifacts/page/tests.rs#verified_publish_reports_a_failed_owner_save_without_losing_the_url` `tests/cli.rs#artifacts_use_the_enclosing_runs_rotated_login_only_for_that_account` `src/artifacts/page/tests.rs#patch_does_not_restore_a_description_from_before_the_base_version` `src/artifacts.rs#editing_an_unknown_shared_link_does_not_make_the_editor_its_owner` `src/artifacts/page/tests.rs#update_uses_owner_and_verifies_source` `tests/cli.rs#the_artifact_hook_never_moves_the_login_even_with_the_old_opt_in`

**Evidence** The maintainer reported the isolated HTTP 403 and rejected a temporary global switch. The previous wrapper successfully read and patched the owned HTML via Frame. Mock requests cover the shared and owned paths.

**Revisit** When Claude offers a supported page API or lets a hook serve the result with normal tool authorization.

**Alternatives** An isolated Claude Code process still depends on native tool availability. Switching the active login can stop unrelated sessions.

**Consequences** The Frame protocol can change. Plain HTML pages are supported. Comments, data and native editors stay in Claude Code. The legacy environment variable has no effect. The agent retained all three hook events for upgrades. A failed archive leaves a restore that an older binary can replay, so the hook reports the failure and the rollback instructions require checking the ledger.
