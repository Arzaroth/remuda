# DEC-20261224-ea3317 Picking a figure on the Usage page drives its chart

**Kind** Rule

**Status** active

**Who** The maintainer asked for usage insights where picking a figure drives the chart. The written brief asked for spend, tokens, output tokens and sessions as a single choice, a split by model, CLI or login, legend entries that switch off, tokens by kind and a ranked list. The colours, the fold past six entries, the per-CLI limit on sessions and what is remembered are Claude's defaults.

**When** 2026-12-24

**What** The Spend tab's four figures are radio buttons, and the one chosen is what the chart, its split and the ranked list measure. A series takes its place and colour from its spend over the whole range, so a filter, a measure or a hidden series never repaints it. The first six entries of a split have a colour of their own, and the rest are one series. A hidden series leaves the bars and the scale, while the figures and the ranked list still count it. The page then says how many are hidden and what they add up to, beside Show all, which also brings back a chart with every series hidden. Sessions split by CLI only. The measure and the split are kept in localStorage (remuda-usage-view). The range is kept until the page reloads, and hidden series until the split changes or the tab closes.

**Why** Radio buttons give a single choice to a keyboard and a screen reader without code of its own. The seventh chart colour is close to the first, and the fold keeps them from meeting in one bar. Counting hidden series everywhere but the bars keeps a total from changing because of what is drawn. Nothing in this repository says whether the spend export counts a session that used two models or logins once, so splitting sessions that way could count one twice.

**Where** `web/src/insight.ts#stacks` `web/src/insight.ts#places` `web/src/insight.ts#sift` `web/src/insight.ts#ranking` `web/src/insight.ts#splitFor` `web/src/usageView.ts` `web/src/components/Usage.tsx#Spend` `web/src/components/Usage.tsx#Figures` `web/src/components/Charts.tsx#Toggles` `web/src/components/Charts.tsx#StackedBars`

**Tests** `web/src/insight.test.ts` covers the stacks, the fold, stable places, hidden series, the ranking and the split of sessions. `web/src/scale.test.ts` covers the axis and where the bars stand.

**Evidence** brain/features/web-page.md, Usage. The branch feature/usage-overview replaced the daily cost lines per CLI and the fixed lists by login and by model on 2026-12-24.

**Revisit** If the export says how it counts a session across models and logins, or the chart gains more colours that stay apart.
