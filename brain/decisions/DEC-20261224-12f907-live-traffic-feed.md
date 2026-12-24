# DEC-20261224-12f907 The page picks up proxy attempts from a short list in memory

**Kind** Rule

**Status** active

**Who** The maintainer asked for a live view of the proxy's routing on the dashboard. The written brief asked for the fields, the guards, bounded memory, no reading of the log for each request, no second copy of the rests, and a proxy no page can slow. The pull, the length of the list and the words for an outcome are Claude's defaults.

**When** 2026-12-24

**What** serve keeps the last 512 attempts in memory. POST /api/proxy/traffic answers those after the number the page last saw, with the time the run began, the time now, and the logins at rest. An attempt has its place in the list, its request's number, the key's name, provider, model, account id, login name, outcome, whether the proxy moved on, when it ended and how long it took. A name of a model is clipped to 200 characters. The key's name is looked up when the page asks, and a key since removed has none. An outcome is ok, refused (4xx, 503 or 529), failed (any other status, an unreachable provider or an answer that broke off) or canceled. Rests are read from the router's own memory at each answer. An attempt ended when its request arrived plus the time its record gives, not when it was noted, which can be later while the router looks for another target. There is no new stream: the number of attempts is part of what /api/events watches, so the page is told whether or not the request log can be written.

**Why** A pull leaves nothing for the proxy to wait on while a page reads or stalls, and needs no limit on listeners. The lock is held only to copy the rows a page has not seen, 512 short ones at most. /api/events looks every two seconds, which is soon enough for requests that take seconds and are told only once they end. A client writes the name of its model, so an unclipped one could hold megabytes. The list is empty after a restart rather than rebuilt from the log, which cannot tie attempts together.

**Where** `src/proxy/traffic.rs#Feed` `src/proxy/traffic.rs#Try` `src/proxy/traffic.rs#outcome` `src/serve/traffic.rs#traffic` `src/serve/traffic.rs#rests` `src/serve.rs#fingerprint` `src/proxy/scoped.rs#resting`

**Tests** `src/serve/traffic/tests.rs` covers a fallback over mock endpoints, the exact fields, secrets, the log's lines old and new, the guards, pages that stop reading and a log that cannot be written. The tests of `src/proxy/traffic.rs` cover the bound, clipping, outcomes and an attempt noted late.

**Evidence** brain/features/proxy.md, What the page watches. The two seconds are Limits::watch_every in src/http.rs.

**Revisit** If two seconds feels late, or the page must show requests before they end.
