# DEC-20261218-73a6e3 A banked reset is shown by the kind TokenGauge names

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch feature/banked-reset-kinds, merged as PR 80 (f8a97a6), with a Claude co-author. The commits do not say who first proposed it.

**When** 2026-11-10

**What** A Claude login's banked resets get one row per kind as claude.ai lists them (1 Fable reset, 1 weekly reset), each with its own button and expiry. Kinds the page cannot name get a row with no button, and a count TokenGauge does not split, or splits into more than it holds, stays one plain row. A Fable reset says when it also clears the 5-hour limit.

**Why** claude.ai names a reset by what it clears, and spending the wrong kind wastes a reset. A count the page cannot attribute to a kind must not offer a button that might spend the wrong one. The server separately refuses a grant with nothing to clear.

**Where** `web/src/banked.ts#bankedRows` `web/src/components/Group.tsx#Logins` `crates/remuda-core/src/claude.rs#usable_grant`

**Tests** `web/src/banked.test.ts` gives each kind its own row, keeps one plain row when the count is not split, and keeps the kinds it knows when TokenGauge counts more. `crates/remuda-core/src/claude.rs#a_grant_whose_limits_are_all_unused_is_never_spent` covers the server side.

**Evidence** PR 80 'Name a banked reset's kind, and never spend one with nothing to clear' (f8a97a6, 2026-11-10). brain/features/web-page.md describes the rows.

**Revisit** If the page needs a button per grant rather than per kind. TokenGauge names one grant per kind since [DEC-20261224-6b2985](DEC-20261224-6b2985-reset-names-its-grant.md), which leaves these rows as they are.
