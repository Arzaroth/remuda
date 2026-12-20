# DEC-20261220-e78c45 Recover a verified active Codex login after repeated live rejection

**Kind** ADR

**Status** active

**Supersedes** DEC-20261218-42b469

**Who** The user requested unattended recovery. The coordinating agent specified the TokenGauge v1 interface and existing safeguards. The Remuda agent chose one early attempt per seat, the local record size limit, the conditions for rearming it and the private installation marker.

**When** 2026-12-20

**What** Keep the expiry policy of DEC-20261218-42b469, including the 15 minute default grace and active opt-out. Before access-token expiry only Codex can renew, with a verified seat, matching workspace and a private v1 JSON object from TokenGauge. The latest live rejection must be within 30 minutes and two distinct observations of that exact access token must span the configured grace. Reserve one attempt durably, then recheck the login and sessions. Restore the prior budget on deferral before the grant. Permit a new interval after a new capture or after fresh named quota confirms recovery. Installing an already saved rotation spends no grant. Check any existing marker before granting. Always attempt the named save after rotation even if marker creation fails. When expiry does not increase, use the private digest of the exact ordered pair to recover from either a failed install or a failed save. Keep a set-aside copy on partial failure when possible.

**Why** A live usage request can receive HTTP 401 while the access token still has days left. The upstream cause is unknown. A single error, granting a replacement token or removing evidence cannot establish recovery. Repeated grants risk exhausting a rotating login. A session can start during a budget write. A replacement can expire at the same time or sooner. Expiry alone can then cause sync to prefer the spent login.

**Where** `crates/remuda-core/src/ops.rs#pending_rotation` `crates/remuda-core/src/ops.rs#install_marker` `crates/remuda-core/src/ops.rs#renew_active` `src/recovery.rs#reserve` `src/gauge.rs#confirmed_codex_usage` `src/commands.rs#refresh` `src/main.rs#Refresh` `src/serve.rs#RefreshScope` `src/config.rs#active_after_ms` `crates/remuda-core/src/ops.rs#refresh_active_with_recovery` `crates/remuda-core/src/ops.rs#recover_codex`

**Tests** `tests/cli.rs#an_invalid_marker_defers_recovery_without_spending_the_grant_or_budget` `tests/cli.rs#a_marker_failure_during_the_grant_does_not_skip_the_named_save` `tests/cli.rs#sync_recovers_a_shorter_lived_rotation_after_a_failed_named_save` `tests/cli.rs#a_session_starting_during_reservation_cancels_the_attempt` `src/recovery.rs#evidence_is_private_bounded_and_strict` `tests/fixtures/tokengauge-codex-401.json` `src/recovery.rs#shared_v1_fixture_requires_two_recent_observations_of_the_exact_access_token` `src/recovery.rs#only_a_later_sign_in_or_confirmed_quota_rearms_the_seat` `tests/cli.rs#scheduled_recovery_nudges_once_and_routing_waits_for_fresh_quota` `tests/cli.rs#a_failed_grant_stays_spent_across_runs_and_never_logs_the_response` `tests/cli.rs#a_concurrent_cli_change_wins_and_the_saved_rotation_needs_no_second_grant` `crates/remuda-core/src/process.rs#sessions_open` `src/commands.rs#an_active_login_expired_past_the_grace_is_renewed_in_the_store_and_the_cli`

**Evidence** The reported early rejection and the agreed synthetic v1 fixture. The previous expiry-only rule and its rationale remain in DEC-20261218-42b469.

**Revisit** If TokenGauge can supply explicit success tied to a token, if the file format changes, or if the Codex session or grant model changes.

**Alternatives** Polling usage again adds a second source of observations. Starting Codex has unrelated launch effects. A time-only cooldown or a budget per token allows repeated grants during a persistent outage.

**Consequences** Older producers keep expiry-only behavior. A crash or failed grant can consume the early attempt. The timer may need another run to observe recovery, and a login without trustworthy positive evidence can require a new sign-in. No provider credential or sidecar format changes. Routing continues to require its usual quota evidence.
