# DEC-20261223-8281ea Value incomplete weeks

**Kind** Rule

**Status** active

**Who** The implementing agent chose how to handle missing readings after reproducing two review findings on the maintainer's Value correction.

**When** 2026-12-23

**What** Keep the final readings of duplicate closed weeks separate from the retained samples. Use them to recover the last percentage before an overlapping refill. Only an observed sample can supply a missing weekly baseline after a Fable reset. When a Claude trail expires without evidence of closure, show the last observed usage and spend through the deadline with `missingFinal`. Omit the weekly rate and model intervals and exclude it from comparisons and plan weights.

**Why** A final percentage can survive the loss of the samples needed to identify the first post-reset reading. Using it as the starting point can discard a whole period of spend. A scheduled deadline alone cannot establish that the percentage includes all of the spend.

**Where** `src/value.rs#merge_week` `src/value.rs#trim_overlap` `src/value.rs#weeks` `web/src/value.ts#usual` `web/src/components/Value.tsx#flags`

**Tests** `src/value.rs#a_missed_reset_still_splits_spend_when_the_samples_expire` `src/value.rs#fleet_keeps_a_closed_reading_without_samples_when_trimming_a_peer` `src/value.rs#an_expired_trail_is_not_a_completed_measurement` `web/src/value.test.ts`

**Evidence** On 6fe2510 a duplicate changed the post-reset dollars from $196 to $0. A trail with a 60% last observation and $120 of later spend yielded $2 per point despite the missing final reading. This refines DEC-20261222-bb6772 and DEC-20261221-67ab78.

**Revisit** If TokenGauge records a durable post-reset baseline or supplies a final reading separately from an expired trail.
