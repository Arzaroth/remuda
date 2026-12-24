# DEC-20261224-b27153 The Overview plays back requests that have ended, a few at a time

**Kind** Rule

**Status** active

**Who** The maintainer asked for a live view of the proxy's routing with small animations on the dashboard. The written brief asked for keys, models and logins joined by lines, a light that goes out neutral and comes back with the outcome, fallbacks as they happened, rests, counts, a fold, a limit for bursts, nothing replayed, and a form for reduced motion and phones. The numbers, the places, the wording and what is dropped are Claude's defaults.

**When** 2026-12-24

**What** Between the figures and the quota tiles, a panel joins the keys, models and logins of the last 15 minutes by the ways tries took. A light travels each new request's tries one after the other, comes back with a tick, a cross or another mark, and lights the edge of each stop. At most six requests are drawn at once and the last four tries of one. Past that, requests are counted and never queued. Nothing is drawn that ended over six seconds ago, before the page looked, or while it was hidden, folded, too narrow or asked for less motion. A column shows the most used, logins at rest first, up to six, and one stop for the others, which their lights go through. The counts take a request once, by its last try, and a request whose next target has not answered has no outcome yet. A login rests for one model, so its stop names the model. The page says that requests show once they have ended and that a CLI talking to its provider is not here. Below 520 pixels the last three requests in words take the place of the map. The words are there at every width, and are what a screen reader gets, without being announced. With the proxy off the panel takes no room, and without recent requests it is one line. The fold is kept in localStorage (remuda-live-folded).

**Why** The proxy records a try once it has ended, so a light is a replay and must not read as work in progress. A queue of lights would fall behind the proxy and show a burst long after it. Six cross a map this size without hiding each other. The order of a column does not follow its counts, or stops would trade places as requests come in. Animations run in the browser and end by themselves, so an idle page does nothing but count a rest down.

**Where** `web/src/components/Live.tsx#Live` `web/src/components/Live.tsx#fly` `web/src/traffic.ts#flights` `web/src/traffic.ts#fresh` `web/src/traffic.ts#merged` `web/src/traffic.ts#cast` `web/src/traffic.ts#tally` `web/src/traffic.ts#LIGHTS` `web/src/state.ts#pulse`

**Tests** `web/src/traffic.test.ts` covers grouping, a burst of 500, a page that was not watching, a restart, choosing what to show, counts and rests.

**Evidence** brain/features/web-page.md, Overview. Checked by hand on 2026-12-24 with the built binary, mock providers and a headless browser: a refusal and the next target crossed the page, starting 0.6 seconds after the client's answer.

**Revisit** If the proxy tells of a request before it ends.
