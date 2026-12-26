# DEC-20261226-017c90 Planned resets

**Kind** ADR

**Status** active

**Who** The maintainer requested planned resets in both projects. The implementing agent chose the private file, scope keys, one-hour grace period and confirmation rule.

**When** 2026-12-26

**What** Remuda writes a JSON array to `.planned-resets.json` in the store under the store lock. Entries have a unique id, provider, optional login name and duration in minutes, and at and created in Unix milliseconds. Null scopes cover all logins or durations. Plans can shorten a forecast and affect balanced scores. Only observed deadlines control availability and reservations. An opening at or after a plan confirms that window. Use the deadline to estimate the opening only if the observation is absent. Missing readings leave the plan cancellable. A named plan can use an unnamed reading only for the confirmed active login. The CLI, daemon and Quota reject unnamed readings from before the last switch for login-specific plans, including when a newer snapshot carries an older sample. The implementing agent retained the opening of a closed window for confirmation only, so a short window can confirm a plan throughout the grace period while the snapshot still describes it. The implementing agent chose to hold only balanced selection on plan read failures so a malformed file cannot silently reverse the ranking or hide unrelated diagnostics. Ignore unconfirmed plans after one hour and prune them on the next edit.

**Why** An announced refill changes how fast someone can use quota. Rollouts can arrive late or miss a login. Forecasting a refill must never release an exhausted login or write a false usage record.

**Where** `src/planned.rs#apply` `src/planned.rs#run` `src/auto.rs#score` `src/commands.rs#auto` `src/main.rs#Reset` `src/gauge.rs#window` `src/serve.rs#api` `src/routing/mod.rs#from_entries` `web/src/components/Quota.tsx#PlannedResets` `web/src/quota.ts#deadline` `web/src/quota.ts#project` `web/src/styles.css` `web/src/types.ts#ResetPlan` `brain/impact.json`

**Tests** `tests/cli.rs#planned_resets_are_scoped_sorted_and_cancellable` `src/auto.rs#planned_deadline_changes_balance_but_cannot_free_a_full_login` `src/planned.rs#only_observed_openings_confirm_a_planned_reset` `src/serve.rs#the_page_plans_and_cancels_without_redeeming_a_reset` `src/warm.rs#five` `web/src/quota.test.ts` `src/serve.rs#planned_resets_need_all_logins_and_invalid_plans_hold_balancing` `src/serve.rs#planned_reset_follows_only_the_active_unnamed_reading` `tests/cli.rs#invalid_plans_only_hold_balanced_auto_previews` `tests/cli.rs#reset_list_confirms_only_fresh_unnamed_windows_for_the_active_login` `src/serve.rs#planned_reset_auto_scores_use_the_provider_sample_after_a_switch` `src/planned.rs#elapsed_short_windows_keep_confirmation_without_reopening_quota`

**Evidence** The maintainer asked for advance pacing on successive announced Codex resets. TokenGauge records the reader in DEC-20261226-c8ec9e.

**Revisit** When providers publish planned and observed reset events.

**Alternatives** Overwriting resetsAt would make auto mode assume an exhausted window had refilled. A browser preference would be invisible to the CLI and TokenGauge.

**Consequences** Both programs must read the same local store. A scoped plan follows the login name. A forecast assumes an early refill replaces the current deadline and the next window begins on use.
