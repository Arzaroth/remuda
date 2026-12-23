# DEC-20261221-67ab78 Value window reconciliation

**Kind** Rule

**Status** active

**Who** The maintainer reported implausible same-day rows. The implementing agent chose the matching conditions and timing tolerance.

**When** 2026-12-21

**What** Merge full Claude weeks for the same resolved account, login and meter with deadlines within two seconds. Keep the latest reading and the combined samples. For an in-place refill discard older-window readings from the next period. Match a confirmation up to two seconds after a lower reading only if its pre-reset figure agrees. With no local event, count the weekly remainder only when both meters drop at the same opening and first sample and Fable reaches zero.

**Why** Different devices can report fractional seconds for the same deadline, miss a refill or see it before the response arrives. The tolerance covers that jitter while requiring evidence of the same window or drop. A minimum duration would also discard real, closely spaced resets.

**Where** `src/value.rs#reconcile_windows` `src/value.rs#merge_week` `src/value.rs#trim_overlap` `src/value.rs#refilled_at` `src/value.rs#weeks`

**Tests** `src/value.rs#fleet_keeps_a_closed_reading_without_samples_when_trimming_a_peer` `src/value.rs#fleet_aliases_share_one_week_even_when_their_timestamps_differ` `src/value.rs#fleet_readings_after_a_refill_do_not_replace_the_pre_reset_meter` `src/value.rs#fleet_drop_and_confirmation_are_one_refill_despite_polling_skew` `src/value.rs#fleet_paired_drops_keep_the_weekly_remainder_without_a_local_log`

**Evidence** Maintainer report on 2026-12-21 and synthetic reproductions of overlapping weekly histories and the confirmed reset timeline.

**Revisit** When TokenGauge records a stable identifier for each refill across devices.
