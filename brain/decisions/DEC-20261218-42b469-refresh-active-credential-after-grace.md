# DEC-20261218-42b469 Refresh the active credential only once it has been expired a while

**Kind** Rule

**Status** superseded

**Who** The maintainer committed the change on branch feature/refresh-expired-active with a Claude co-author (d9033b5, 42cd369). The commits do not say who proposed the grace period. The 15 minute default is recorded without a derivation.

**When** 2026-11-30

**What** `refresh` skips the active credential while its access token is fresh, and `use` refreshes a target only when it is about to go live. An access token expired for `[refresh] active_after` minutes (15 by default) is renewed through the same path as `use`: re-read under the live lock, saved to the store, written over the login it read, which a running CLI adopts on the file change. `[refresh] active = false` restores the older rule of never refreshing the active credential.

**Why** The CLI refreshes its own login on its own schedule, and if remuda refreshed it too the two would race on one rotating refresh token and one would lock the other out. That race needs a CLI spending the token, and a CLI in use renews it before it expires, so a token expired for the grace is most likely one nobody is renewing. Leaving it only made the user switch away, refresh and switch back, which is the same refresh and write with two switches around it. This is a heuristic: the write over the login read is what catches a CLI that renewed it after all, and Codex, which keeps its login in memory, is waited out as auto mode waits for it.

**Where** `crates/remuda-core/src/ops.rs#refresh_active` `src/commands.rs#refresh` `src/config.rs#active_after_ms` `src/config.rs#default_active_after`

**Tests** `src/commands.rs#an_active_login_expired_past_the_grace_is_renewed_in_the_store_and_the_cli` `src/commands.rs#an_active_login_inside_the_grace_or_with_renewal_off_is_left_to_its_cli` `src/config.rs#renewing_the_active_login_is_on_after_fifteen_minutes_and_can_be_moved_or_turned_off` `src/commands.rs#an_active_login_a_run_session_holds_is_never_renewed`

**Evidence** Retired register entry of the same name, which replaced 'Never refresh the active credential' (7db12c0, 2026-09-28) in 42cd369 on 2026-11-30.

**Revisit** If a supported CLI starts renewing tokens after expiry, or the grace proves too short for an idle CLI waking up.

**Alternatives** Refreshing at expiry with no grace races an idle CLI waking at that moment. Spawning the CLI to refresh itself ties the timer to each CLI's command line and starts whatever a CLI does on launch.
