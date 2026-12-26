# DEC-20261226-1f1a38 Tell users when a login needs attention

**Kind** Rule

**Status** active

**Supersedes** DEC-20261218-db8324

**Who** The maintainer requested warnings without TokenGauge and approved the seven-day window. Codex chose the rejection marker format and error classification.

**When** 2026-12-26

**What** Keep the shared OAuth client and 30 second timeout. Classify explicit invalid grants and reused, revoked or expired refresh tokens on HTTP 400, 401 or 403 and Cursor's logout signal. Show the status alone for other token errors. A refused refresh records a digest tied to the provider, account, capture and refresh token. A known sign-in deadline warns a week ahead.

**Why** A revoked grant can look healthy until the next request fails. An outage, an inference error or stale rejection from a previous login must not send a user through authorization. Keeping token response bodies out of diagnostics avoids leaking provider data.

**Where** `crates/remuda-core/src/oauth.rs#token_request` `crates/remuda-core/src/cursor.rs#refresh` `crates/remuda-core/src/ops.rs#needs_sign_in` `src/commands.rs#sign_in_warning` `src/main.rs#run` `src/doctor.rs#logins` `web/src/App.tsx` `web/src/components/Health.tsx` `web/src/components/Sidebar.tsx` `web/src/styles.css` `web/src/components/Group.tsx` `web/src/types.ts` `web/src/signin.ts#warning` `crates/remuda-core/src/oauth.rs#client`

**Tests** `crates/remuda-core/src/claude.rs#a_failing_token_endpoint_reports_only_the_status` `src/commands.rs#a_rejected_refresh_is_reported_and_the_run_fails` `src/commands.rs#temporary_refresh_failures_leave_the_warning_deadline_alone` `src/doctor.rs#logins_to_sign_in_again_are_named_with_the_command` `web/src/signin.test.ts` `tests/cli.rs#named_run_warns_about_the_synchronized_login`

**Evidence** Remote user discussion on 2026-12-26 and the earlier helper in 79de216.

**Revisit** When more providers supply refresh deadlines or explicit refusal codes.
