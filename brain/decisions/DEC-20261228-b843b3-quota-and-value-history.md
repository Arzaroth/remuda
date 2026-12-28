# DEC-20261228-b843b3 Quota and value history

**Kind** Rule

**Status** active

**Who** The maintainer reported the blank chart, duplicate account and cramped reset form. The implementing agent chose the layout and overlap rules.

**When** 2026-12-28

**What** Display closed readings before the current trail. A newer trail owns timestamps from its first sample. Never charge a rise between windows. Group Value by provider, login and account while preserving plan periods for estimates. Offer CLIs in use in the labelled reset form. Require a new choice if the selected CLI disappears. Sort by all visible eligible weeks, compare the visible weeks within each run and report missing model data for each run.

**Why** A reset used to hide retained history. Missing plan metadata does not establish a new account or justify comparing different allowances. Reset selectors need room for their arrows.

**Where** `web/src/quota.ts#withHistory` `web/src/components/Quota.tsx#Pool` `web/src/components/Quota.tsx#PlannedResets` `web/src/styles.css` `web/src/value.ts#arrange` `web/src/components/Value.tsx#Value`

**Tests** `web/src/quota.test.ts` `web/src/value.test.ts`

**Evidence** Maintainer screenshots on 2026-12-28 and the retained window contract in `src/gauge.rs`. DEC-20261220-536c78 still governs comparisons.

**Revisit** When TokenGauge supplies a complete cross-window timeline or authoritative historical plan labels.
