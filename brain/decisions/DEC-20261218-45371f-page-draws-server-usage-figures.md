# DEC-20261218-45371f The page draws the server's usage figures, added up as TokenGauge does

**Kind** Rule

**Status** active

**Who** The maintainer committed the weighting on branch feat/ui-refresh (5afe38c, 8a969c4) and moved the sums to Inferfolio in ec2145f. The commits do not say who first proposed it.

**When** 2026-10-08

**What** A CLI's combined meter adds its logins up as TokenGauge's combined header does: each counts by its plan's nominal multiplier, in units of the largest plan, and a login with no known weight is left out and named. Absolute counts every login once, and the switch shows only where TokenGauge reports weights. The sums arrive computed from the server, as DEC-20261218-35dd6c records. A CLI gets a tile only when it has a stored login or is signed in.

**Why** Without weights a Max 20x and a Pro came to 200% instead of 105%. Sending both sums lets the switch between them work without a round trip. A CLI with nothing stored and nobody signed in is noise until an account is added.

**Where** `web/src/windows.ts#shownFor` `web/src/windows.ts#providerUsage` `web/src/windows.ts#carriedSince` `web/src/windows.ts#inUse` `web/src/components/Strip.tsx#Tile` `web/src/components/Strip.tsx#Weighting` `src/shown.rs#shown`

**Tests** `web/src/windows.test.ts` covers which CLIs are in use, what a login's card shows and when figures were carried.

**Evidence** 5afe38c 'weigh the combined meter by plan, with a toggle' (2026-10-08); ec2145f (2026-12-13) moved the plan arithmetic to inferfolio::plans; 56348b9 renamed usage.ts to windows.ts. brain/features/web-page.md, Overview.

**Revisit** If TokenGauge changes how its combined header weighs plans.
