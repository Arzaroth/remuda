# DEC-20261222-93b7a9 Usual week at the usual rate

**Kind** Rule

**Status** active

**Who** The maintainer asked for the usual-week forecast to allow for the offer. Claude chose to learn at the usual rate, to send the offers with the shown state, and to correct the Last 1h, 3h and 6h paces on the same chart.

**When** 2026-12-22

**What** Quota learns a usual week at the usual rate, counting a rise during an offer for what the same work costs outside it, and spends each hour ahead at the rate in force then. A kept up burn follows the rate too. The server sends the offers per provider, and every Claude login is assumed to have them.

**Why** Two weeks of halved use would pull the learnt week down for the eight weeks the samples are kept, and a flat projection misses the change of rate ahead. One table in the server keeps Value and Quota on the same dates.

**Where** `web/src/quota.ts#hourly` `web/src/quota.ts#steady` `web/src/quota.ts#rateAt` `web/src/components/Quota.tsx` `web/src/types.ts` `src/shown.rs#shown` `src/value.rs#offers`

**Tests** `web/src/quota.test.ts` `src/shown.rs#the_offers_go_with_the_provider_they_change`

**Evidence** [Holiday 2026 usage promotion](https://support.claude.com/en/articles/19096155-holiday-2026-usage-promotion), read on 2026-12-22. The usual week itself is DEC-20261218-8ab08c.

**Revisit** If the offer ends early, or something reports which logins have it.
