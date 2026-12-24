# DEC-20261224-76f38e The Overview compares full days only, and only what is on record

**Kind** Rule

**Status** active

**Who** The maintainer asked for more usage metrics on the dashboard with trends. The written brief asked for four figures, a change against the period just before, no change where the record is short, points for the cache share, and no good or bad colour. How the periods are cut, how the record is judged, the ranges and the refresh are Claude's defaults.

**When** 2026-12-24

**What** A row over the quota tiles shows spend, tokens, the share of input tokens read from cache and requests through the API proxy, for 7, 30 or 90 days, today included. The change leaves today out: the full days of the range against the same days one range earlier. It is a percentage, or points for the cache share. No change is shown when TokenGauge's record starts after the earlier period does, when the request log holds no entry older than that period, when the earlier days had no use, or, for spend, when a row on either side has no price. Today is the browser's, while TokenGauge dates its rows by the server's calendar: with the two in different days, one side of the change can be a day off. The range is kept in localStorage (remuda-overview-days). The row asks again every five minutes while the page is visible.

**Why** Today is not over, so counting it would make every morning look like a drop. Leaving out the same day on both sides keeps the two sides equally long and, over 7 days, on the same weekdays. The server answers for 400 days at most, so 12 months has no earlier period to ask for. The request log drops its oldest entries as it grows, so an entry from before the earlier period is the only proof that the whole period is there. TokenGauge runs for each answer, and this page is often left open.

**Where** `web/src/compare.ts#periods` `web/src/compare.ts#spendFigures` `web/src/compare.ts#requestFigure` `web/src/compare.ts#changeText` `web/src/compare.ts#GLANCES` `web/src/components/Glance.tsx#Glance` `web/src/components/Charts.tsx#Spark` `web/src/scale.ts#sparkline`

**Tests** `web/src/compare.test.ts` covers the periods, clock changes in three time zones, a single day, a short or missing record, rows without a price and points. `web/src/scale.test.ts` covers the small lines.

**Evidence** brain/features/web-page.md, Overview. The 400-day limit is the clamp on `/api/usage/` in src/serve.rs, and the log's range starts in src/usage.rs.

**Revisit** If the server says which day it is, says how far back its request log is complete, or answers for more than 400 days.
