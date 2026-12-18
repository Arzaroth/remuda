# DEC-20261218-8ab08c Quota projects a usual week, in percent

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch feature/usual-week with a Claude co-author (88e9399). The commits do not say who first proposed it. TokenGauge was changed to keep closed windows' samples for eight weeks.

**When** 2026-11-11

**What** The Quota card projects a usual week learnt from what the pool's percent did hour by hour over the weeks on record. An hour every login sat full is left out.

**Why** Spending the last 1, 3 or 6 hours' burn around the clock drains in two days a pool that a person working days spends in five. A week's total from TokenGauge's closed windows is capped at 100%: a login spent in two days and idle after says it needed what it held, not what was wanted, and nothing of when. Spend in dollars would need each login's dollars per percent, which drifts with the model mix and is what the Value tab measures, so the projection would move whenever the price of a percent did. When every login sat full, nothing shows what was wanted; a login at its cap does not hide the pool's need while another has room, because a switch moves the spending there.

**Where** `web/src/quota.ts#usual` `web/src/quota.ts#project` `web/src/quota.ts#rateAt` `web/src/components/Quota.tsx` `src/gauge.rs#trails`

**Tests** `web/src/quota.test.ts` `src/gauge.rs#each_window_carries_the_closed_instances_kept_with_their_samples_oldest_first`

**Evidence** Retired register entry of the same name, added in 88e9399 on 2026-11-11.

**Revisit** If TokenGauge's sample retention changes or users' weeks prove too irregular for one usual week.

**Alternatives** Recent burn around the clock. A week's total from closed windows. Spend in dollars converted to percent.
