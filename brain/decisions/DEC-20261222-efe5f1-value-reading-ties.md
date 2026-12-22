# DEC-20261222-efe5f1 Value reading ties

**Kind** Rule

**Status** active

**Who** The implementing agent chose the tie and closure rules after reproducing two review findings on the maintainer's Value correction.

**When** 2026-12-22

**What** When combining duplicate Claude weeks, use the latest observation. At equal times keep the higher percentage and treat either closure as authoritative. A subsequent opening on that meter ends the earlier period. Before the scheduled deadline, a closed Claude week without a successor counts spend through its last observation if available.

**Why** Equal-time samples already keep the higher value. A different total distorts dollars per point. A peer can still report an old open trail after a refill, attributing subsequent spend to both periods.

**Where** `src/value.rs#merge_week` `src/value.rs#trim_overlap` `src/value.rs#weeks`

**Tests** `src/value.rs#fleet_simultaneous_readings_agree_with_the_last_interval` `src/value.rs#fleet_stale_trail_cannot_reopen_a_closed_week_or_repeat_refill_spend`

**Evidence** Synthetic tests on c863b0c reproduced both the conflicting total and the extra spend from a stale trail. Extends DEC-20261221-67ab78.

**Revisit** If TokenGauge supplies an explicit closure time for each merged period.
