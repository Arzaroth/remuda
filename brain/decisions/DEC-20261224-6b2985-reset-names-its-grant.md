# DEC-20261224-6b2985 A banked reset is spent by the id TokenGauge names when the usage endpoint answers 429

**Kind** Rule

**Status** active

**Who** The user reported the failed resets, asked how T3 Code does it and approved sending the reset with TokenGauge's id and no usage request first. After review, Claude changed that to asking the endpoint first and using the id when it answers 429, and proposed the limits on which figures count and the one-hour claim.

**When** 2026-12-24

**What** Spending a reset asks the usage endpoint which one it would accept. When that answers 429, the reset of the kind asked is the `grantId` TokenGauge's snapshot names for that login. It names none when its figures could be wrong: older than 90 minutes, another account's, from before a confirmed reset on it, from before one of the login's windows started over, or for a reset that is idle or expired. A reset that got no answer is finished before another of its kind is chosen, for that account, under the same `request_id` and for an hour. A refusal of the second try does not end that. Percentages from the snapshot, or from the first try of a reset asked for again, are not logged as readings of the moment it was spent.

**Why** Claude rate-limits the usage endpoint. On 2026-12-24 four clicks in five minutes failed with `usage endpoint answered 429` before the reset was ever asked for. A spent reset cannot be taken back, so the live answer is used whenever there is one: a reset spent on claude.ai or on another machine is in no log here, and figures from before it would spend a second one that clears nothing. A fresh `request_id`, or another grant, after an answer that was lost could do the same.

**Where** `src/gauge.rs#known_grant` `crates/remuda-core/src/claude.rs#spend` `crates/remuda-core/src/claude.rs#unanswered` `crates/remuda-core/src/provider.rs#UsageRateLimited` `src/serve.rs`

**Tests** `src/serve.rs#a_reset_tokengauge_named_is_spent_while_the_usage_endpoint_answers_429` `src/serve.rs#what_the_endpoint_says_now_wins_over_tokengauges_figures` `src/serve.rs#a_reset_nobody_answered_for_is_finished_before_another_is_chosen` `src/serve.rs#figures_that_could_be_wrong_name_no_reset` `src/serve.rs#only_a_confirmed_reset_makes_older_figures_wrong` `src/serve.rs#another_accounts_figures_name_no_reset` `crates/remuda-core/src/claude.rs#a_reset_with_no_answer_is_asked_again_under_the_same_request` `crates/remuda-core/src/claude.rs#only_a_reset_nobody_answered_for_is_taken_up_first`

**Evidence** remuda's log on 2026-12-24, 01:40 to 01:46. T3 Code 0.1.17 spends the grant from its last snapshot and keeps one request id until Claude answers (`apps/server/src/provider/claudeResetCredits.ts`, `resetCreditCoordinator.ts`). The reviews on Arzaroth/remuda#128 found the ways a second reset could go.

**Revisit** If Claude stops accepting a grant id read earlier, or answers a repeated `request_id` with a second reset. The claim is kept in memory, so it does not outlive a restart of `remuda serve`.
