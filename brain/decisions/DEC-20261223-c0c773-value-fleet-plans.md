# DEC-20261223-c0c773 Value fleet plans

**Kind** Rule

**Status** active

**Who** The implementing agent chose how to preserve the maintainer's plan history when reconciling duplicate Claude weeks.

**When** 2026-12-23

**What** Combine plan observations from duplicate full weeks in time order before splitting on resets. When a device kept polling through a refill, move its later plan observations to the following period. Keep the last reading at the observed boundary with the previous period. A later confirmed reset can move intervening observations back.

**Why** Either device may be the only one to record an upgrade. Losing that observation gives a mixed week a rate. Leaving observations after a refill in the earlier week can hide a valid rate there.

**Where** `src/value.rs#merge_week` `src/value.rs#trim_overlap` `src/value.rs#apply_resets`

**Tests** `src/value.rs#fleet_moves_a_plan_seen_between_the_refill_and_its_first_sample` `src/value.rs#fleet_aliases_preserve_plan_changes_in_time_order` `src/value.rs#fleet_stale_trail_cannot_reopen_a_closed_week_or_repeat_refill_spend`

**Evidence** On 609f833 a synthetic week with Pro and Max readings showed $0.66 per point. Combining the plans alone put both plans before a refill when a peer missed the drop. Extends DEC-20261220-536c78 and DEC-20261221-67ab78.

**Revisit** If TokenGauge assigns a stable cross-device period to each observation.
