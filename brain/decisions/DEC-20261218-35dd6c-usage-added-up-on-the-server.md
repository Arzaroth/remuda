# DEC-20261218-35dd6c Usage is added up on the server, the way TokenGauge's panels add it

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch refactor/server-side-plans (4672444) and moved the arithmetic into Inferfolio in ec2145f. The commits do not say who first proposed it.

**When** 2026-10-10

**What** `serve` works out what each login's card shows and both sums over the logins, weighted by plan and absolute, with the shared plan code TokenGauge's panels run (`inferfolio::plans`), and sends them as `shown`. The page only draws.

**Why** The page's TypeScript carried its own copy of TokenGauge's ALL PLANS arithmetic, and two copies drift. With one shared implementation the page's sum is the one TokenGauge's panels print.

**Where** `src/shown.rs#shown` `src/shown.rs#combine` `src/shown.rs#usage_of`

**Tests** `src/shown.rs#logins_weigh_by_plan_in_units_of_the_largest` `src/shown.rs#a_window_is_summed_over_the_logins_that_report_it` `src/shown.rs#absolute_or_unweighed_logins_count_once` `src/shown.rs#a_team_seat_counts_as_its_fraction_of_a_pro`

**Evidence** Commit 4672444 on 2026-10-10 moved the sums from the page to the server with selvedge's plans module. Commit ec2145f on 2026-12-13 moved shared plans and usage formats to Inferfolio.

**Revisit** If TokenGauge's panels stop using the shared plans module.
