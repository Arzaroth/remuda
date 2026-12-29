# DEC-20261228-0bfe68 Inspect completed routes and chart values without relying on motion

**Kind** Rule

**Status** active

**Who** The maintainer asked for more polished presentation, interactions and animation, especially on the dashboard. Codex chose the visual treatments, controls and interaction details.

**When** 2026-12-28

**What** Overview trends shade contiguous values only. A light leaves a short trail while a new attempt crosses the proxy map. Either recent request can highlight its own connections, including fallbacks and grouped stops, for as long as it stays listed on the open map. Selecting a request never replays it. The Usage chart readout works by pointer, touch or a keyboard range control. Pinned dates follow the calendar across refreshes and range changes until they leave the chart. Moving the mouse away restores the keyboard selection in the chart or legend. Usage and Quota track the first touch until release and keep the last completed tap through mouse previews and cancelled gestures. The daily total counts the visible stack. Chart reveals, trails and control transitions respect reduced motion across all three looks.

**Why** A short animation can be missed. Keeping an attempt available to inspect lets people follow a fallback at their own pace. A date can change position at midnight. Keeping the date avoids silently showing a different day. A chart total that follows the visible series explains what the bar measures after filtering. Shading across a missing day would imply a value the page never saw.

**Where** `web/src/App.tsx#App` `web/src/components/Glance.tsx#Tell` `web/src/components/Live.tsx#Live` `web/src/traffic.ts#trace` `web/src/components/Charts.tsx#Frame` `web/src/inspection.ts#createInspection` `web/src/components/Charts.tsx#Spark` `web/src/scale.ts#sparkline` `web/src/styles.css`

**Tests** `web/src/traffic.test.ts` covers retries and grouped paths. `web/src/scale.test.ts` covers gaps and isolated values. `web/src/insight.test.ts` checks hidden series. `web/src/inspection.test.ts` checks date retention, competing contacts and focus after pointer inspection.

**Evidence** Maintainer request on 2026-12-28 and the earlier dashboard brief. Tested the embedded build in Chromium with synthetic accounts, a refusal followed by an answer, keyboard and touch inspection, and reduced motion.

**Revisit** If the map gains a longer history or the charts acquire series that cannot be added together.
