# DEC-20261220-536c78 Value plan periods

**Kind** Rule

**Status** active

**Who** The maintainer requested plan-aware Value history. The implementing agent chose the representation and fallback rules.

**When** 2026-12-20

**What** Separate consecutive weeks by recorded plan name and weight before filtering. Keep unrecorded periods separate. Suppress mixed rates and fit model usage only within a period.

**Why** An upgrade changes the denominator of dollars per percentage point. A mixed meter cannot reliably be split without a reset.

**Where** `src/value.rs#weeks` `web/src/value.ts#plans` `web/src/components/Value.tsx#Value`

**Tests** `src/value.rs#a_plan_change_keeps_spend_but_has_no_weekly_rate` `web/src/value.test.ts`

**Evidence** Maintainer request on 2026-12-20 to distinguish usage before and after a Codex upgrade and backfill the observed change.

**Revisit** If the provider supplies an authoritative split of a mixed meter.
