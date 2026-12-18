# DEC-20261218-ac87d0 Provider marks and colours come from Inferfolio, as TokenGauge's do

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch feature/shared-brands (f793fcb, 0b4ad91, 64a8382). The commits do not say who first proposed it.

**When** 2026-10-22

**What** The page draws each provider with the mark and colours of `inferfolio::brands`, the table TokenGauge draws from, written out into `web/src/icons.ts` by a test. A mark is tinted in its `mark` colour and accents use `color`; either one missing is the page's ink.

**Why** The page and TokenGauge's panels should show a provider the same way, and one table in a shared crate keeps them from drifting. The page makes no external requests, so the table is inlined rather than fetched.

**Where** `web/src/icons.ts#ICONS` `web/src/brand.ts#brand` `web/src/brand.ts#markColor` `web/src/components/ProviderIcon.tsx#ProviderIcon`

**Tests** `tests/brands.rs` fails when `web/src/icons.ts` differs from the inferfolio brands table, and rewrites it with REMUDA_BLESS=1.

**Evidence** f793fcb 'each provider's mark and colour come from selvedge, as TokenGauge's do' (2026-10-22); the source moved to Inferfolio in ec2145f (2026-12-13). brain/architecture/web.md describes the tints and the bless step.

**Revisit** If the page starts loading assets at run time.
