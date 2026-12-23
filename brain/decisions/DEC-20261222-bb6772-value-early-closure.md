# DEC-20261222-bb6772 Value early closure

**Kind** Rule

**Status** active

**Who** The implementing agent chose the evidence for early closure after reproducing the review finding on the maintainer's Value correction.

**When** 2026-12-22

**What** Resolve Claude trails as of the history file's modification time, capped at now. A trail still current in that file contributes up to its deadline. For a closed Claude week without a successor, use the last reading as its end when the file was written at or after the reading but before the deadline. Otherwise keep the scheduled end. A confirmed reset or subsequent opening still takes precedence.

**Why** TokenGauge stores the scheduled deadline and last observation separately. Either a natural expiry or an early reset can have a long gap between them. A file already showing a closed week before its deadline proves early closure even when read later. Reading the timestamp and contents from the same file handle keeps them together across atomic replacements.

**Where** `src/value.rs#ends_at` `src/value.rs#apply_offers` `src/value.rs#history` `src/value.rs#spans` `src/value.rs#weeks`

**Tests** `src/value.rs#an_offer_cannot_change_the_rate_of_a_week_already_closed` `src/value.rs#a_closed_week_keeps_its_spend_when_the_deadline_passes` `src/value.rs#fleet_stale_trail_cannot_reopen_a_closed_week_or_repeat_refill_spend`

**Evidence** On 2c5ed65 an unchanged synthetic file counted $18 before the deadline and $24 afterward. TokenGauge's ClosedWindow stores seenAt as an observation and resetsAt as a deadline. This refines DEC-20261222-efe5f1.

**Revisit** When TokenGauge records a durable closure time. Copying or rewriting a file after the deadline can lose the evidence of early closure if no successor or reset is recorded.
