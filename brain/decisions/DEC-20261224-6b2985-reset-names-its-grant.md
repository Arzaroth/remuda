# DEC-20261224-6b2985 A banked reset is spent by the id TokenGauge names

**Kind** Rule

**Status** active

**Who** The user reported the failed resets, asked how T3 Code does it and approved the change. Claude proposed the design, the limits on which figures count and the one-hour claim.

**When** 2026-12-24

**What** Spending a reset of a kind sends the `grantId` TokenGauge's snapshot names for that login and kind, with no usage request first. The usage endpoint is asked only when the snapshot names none, or when its figures could be wrong: older than 90 minutes, another account's, from before a reset already spent, from before one of the login's windows started over, or for a reset that is idle or expired. A claim that got no answer is asked again under the same `request_id` for an hour.

**Why** Claude rate-limits the usage endpoint. On 2026-12-24 four clicks in five minutes failed with `usage endpoint answered 429` before the reset was ever asked for, and each click was one more request to that endpoint. The figures are bounded because they stand in for the check that a reset has something to clear. A fresh `request_id` on each retry could spend a second reset when the first one went through and only its answer was lost.

**Where** `src/gauge.rs#known_grant` `crates/remuda-core/src/claude.rs#spend` `crates/remuda-core/src/provider.rs#KnownGrant` `src/serve.rs`

**Tests** `src/serve.rs#a_reset_tokengauge_named_is_spent_while_the_usage_endpoint_answers_429` `src/serve.rs#figures_that_could_be_wrong_name_no_reset` `src/serve.rs#another_accounts_figures_name_no_reset` `crates/remuda-core/src/claude.rs#a_reset_with_no_answer_is_asked_again_under_the_same_request`

**Evidence** remuda's log on 2026-12-24, 01:40 to 01:46. T3 Code 0.1.17 spends the grant from its last snapshot and keeps one request id until Claude answers (`apps/server/src/provider/claudeResetCredits.ts`, `resetCreditCoordinator.ts`).

**Revisit** If Claude stops accepting a grant id read earlier, or answers a repeated `request_id` with a second reset.
