# DEC-20261228-69b63e Compare usage and inspect quota forecasts

**Kind** Rule

**Status** active

**Who** The maintainer asked to extend the UI work to Usage, Value and Quota. Codex chose the comparisons, visual hierarchy and interactions.

**When** 2026-12-28

**What** A Spend legend entry highlights the corresponding bars and ranking. Proxy request outcomes can isolate a daily series while keeping the totals in view. Value compares eligible weekly rates on a common scale and marks each account's rate weighted by quota used across visible plan periods. Each row links to the matching history. Quota shows pool capacity and risks before the chart and individual logins below it. The chart supports touch, pointer and keyboard inspection, including the exact reset times.

**Why** Small failure counts can disappear in a busy day. An isolated series makes them legible. Weekly points show how much an account's value varies behind the average used to sort it. The capacity fraction and the exact projected refill help a reader tell how much remains and when it changes.

**Where** `web/src/components/Usage.tsx#Requests` `web/src/components/Usage.tsx#Spend` `web/src/components/Charts.tsx#StackedBars` `web/src/components/Value.tsx#Comparison` `web/src/value.ts#ratedWeeks` `web/src/components/Quota.tsx#PoolChart` `web/src/quota.ts#inspectionTimes` `web/src/styles.css`

**Tests** `web/src/value.test.ts` checks eligibility and weighting. `web/src/quota.test.ts` checks exact cursor stops and boundaries. `web/src/insight.test.ts` covers the chart series.

**Evidence** Maintainer follow-up on 2026-12-28. Tested the production build with synthetic accounts across three looks, including narrow filters, sparse histories, touch, keyboard and reduced motion.

**Revisit** If accounts get a different comparison metric, or the projection gains a finer time scale.
