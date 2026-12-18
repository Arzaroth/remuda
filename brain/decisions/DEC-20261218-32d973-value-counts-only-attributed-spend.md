# DEC-20261218-32d973 Value counts only spend and readings the records show

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch feature/plan-value (113c98d) and refined it on later branches. The commits do not say who proposed each counting rule.

**When** 2026-11-03

**What** The Value view divides a login's API-priced spend by the percent of its weekly window used, week by week. Spend no record attributes is shown beside it rather than guessed at. Spend is cut only at an hour where the reading is known, and an interval an unclaimed or unpriced row touches is discarded. A week is matched by the account TokenGauge recorded it for. A week a moved window cut through is not counted.

**Why** Unattributed spend may be this login's, so assigning it would be a guess. A percent change straddling an hour cannot be split without knowing the reading, and rounding would bias the rate up. A name the store reused for another account must not inherit the old account's weeks. A moved window's percent covers the whole week it cut through.

**Where** `src/value.rs#weeks` `src/value.rs#intervals` `src/value.rs#split_at` `src/value.rs#matched_until`

**Tests** `src/value.rs#a_week_with_unpriced_use_no_login_claims_says_so` `src/value.rs#model_spend_skips_ambiguous_intervals_and_stops_at_a_refill_or_the_export` `src/value.rs#a_week_counts_the_account_it_was_recorded_for_when_the_name_moved_on` `src/value.rs#a_login_whose_weekly_window_moved_keeps_its_earlier_weeks`

**Evidence** Commit 113c98d on 2026-11-03. The module documentation of src/value.rs and brain/features/web-page.md give the counting rules and their reasons.

**Revisit** If TokenGauge exports spend already split by weekly window.
