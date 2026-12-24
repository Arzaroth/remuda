# DEC-20261218-7b0b90 The Usage tab draws TokenGauge's prices, never its own

**Kind** ADR

**Status** active

**Who** The maintainer committed it on branch feature/usage-tab (3cc7c1d, 350ea59). The commits do not say who first proposed it.

**When** 2026-11-01

**What** The spend on the page is `tokengauge --usage-json` as printed, run by `serve` when the tab asks, in the `inferfolio::usage::export` format. Requests are the exception: only the proxy saw their outcome, timing and key, so that view is remuda's own log and carries no price. The Value view divides TokenGauge's priced spend by each login's weekly percent; the page arranges the weeks the server joined and prices nothing.

**Why** Pricing tokens in remuda would mean a second copy of TokenGauge's table, its archive of past prices and its long-context tiers, and the two would disagree, as the page and the panel once did over a window drawn in the wrong slot. remuda runs the binary rather than reading TokenGauge's store because the store holds tokens and the prices are TokenGauge's to apply.

**Where** `src/usage.rs#spend` `src/usage.rs#proxied` `src/serve.rs#App.spend` `crates/remuda-proxy/src/journal.rs#Trace` `web/src/spend.ts` `web/src/requests.ts` `web/src/components/Usage.tsx` `web/src/components/Chips.tsx` `web/src/components/Charts.tsx` `web/src/scale.ts` `web/src/value.ts#rate` `web/src/value.ts#arrange` `web/src/components/Value.tsx#Value`

**Tests** `src/serve.rs#the_spend_is_tokengauge_s_export_with_the_logins_it_names` `src/serve.rs#without_a_tokengauge_that_exports_the_spend_says_why` `crates/remuda-proxy/src/journal.rs#how_a_request_ended` `web/src/spend.test.ts` `web/src/requests.test.ts` `web/src/scale.test.ts` `web/src/value.test.ts`

**Evidence** Retired register entry of the same name, added in 350ea59 on 2026-11-01. The Value view came in 084e900 on 2026-11-03.

**Revisit** If TokenGauge stops shipping a usage export.

**Alternatives** A price table in remuda. Reading TokenGauge's store directly.

**Consequences** The Usage tab needs a TokenGauge that exports spend, and says why when it does not.
