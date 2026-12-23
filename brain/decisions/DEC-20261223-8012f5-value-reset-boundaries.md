# DEC-20261223-8012f5 Value reset boundaries

**Kind** Rule

**Status** active

**Who** The implementing agent chose the fallback for the maintainer’s Value correction after reproducing two review findings.

**When** 2026-12-23

**What** Partition archived readings at each reset. When the reset log lacks a percentage, use the latest reading strictly before the reset within that period. Keep post-reset baselines limited to samples. Determine whether the week lacks a final reading after confirmed resets and before splitting at offer boundaries. Both offer parts inherit that status.

**Why** A reset ends a period. A change to the offer only changes pricing. Treating an offer boundary as closure would allow an incomplete week into the rate comparison.

**Where** `src/value.rs#split_at` `src/value.rs#last_reading` `src/value.rs#weeks` `src/value.rs#apply_offers`

**Tests** `src/value.rs#archived_readings_belong_only_to_their_reset_period` `src/value.rs#both_parts_of_an_expired_trail_lack_a_final_reading`

**Evidence** On 9779e0a two archived observations on opposite sides of a reset gave 0% instead of 52% for the first period. An expired trail cut by an offer showed $0.96 per point for the earlier part. This refines DEC-20261223-8281ea.

**Revisit** If the producer exports explicit reset boundaries with final percentages for every period.
