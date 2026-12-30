# DEC-20261230-c7aee9 Use available console width and preserve charts during updates

**Kind** Rule

**Status** active

**Who** The maintainer approved the interactive prototype and requested shared charts, an initial draw, incremental updates, and clearer Remote access settings. Codex chose the width cap and interpolation details.

**When** 2026-12-30

**What** Align the notice and pages up to 2160px wide. Keep limits on Overview and provider pages. Pair daily trends with the selected totals, starting with CLI lines, and select the table breakdown independently. Reuse chart geometry and motion across the console. Keep series mounted across refreshes and respect reduced motion. Describe how devices connect to the web console separately from the API proxy's HTTPS settings.

**Why** A narrow centered column wasted space on wide screens. Replaying a whole chart on an unrelated change obscured the values that actually moved. Calling both connection modes HTTPS misrepresented direct HTTP.

**Where** `web/src/requests.ts#requestWindow` `web/src/components/Charts.tsx#ChartRows` `web/src/components/Glance.tsx#Glance` `web/src/components/Quota.tsx#Quota` `web/src/components/Usage.tsx#Figures` `web/src/components/Value.tsx` `web/src/components/Strip.tsx#Strip` `web/src/components/Remote.tsx#Remote` `web/src/insight.ts` `web/src/plot.ts#transition` `web/src/scale.ts#sparkline` `web/src/styles.css` `web/src/usageView.ts` `web/src/value.ts#accountKey`

**Tests** `web/src/requests.test.ts` `web/src/plot.test.ts` `web/src/scale.test.ts` `web/src/insight.test.ts` `web/src/remote.test.ts`

**Evidence** Maintainer feedback and approval of the interactive HTML prototype on 2026-12-30. Tested the embedded page in headless Chromium with mock endpoints. Changing weighting retained the Overview elements. Live readings moved the Spend, Proxy requests, Value and Quota lines without replaying the initial draw.

Codex reproduced two review findings on 2026-12-30 in PR #160. Quick visibility changes now resume from the displayed points. Proxy totals and series use the same local dates so a server in another time zone cannot add an off-chart request to the summary.

**Revisit** If console connections gain native TLS or usage moves to streaming samples.
