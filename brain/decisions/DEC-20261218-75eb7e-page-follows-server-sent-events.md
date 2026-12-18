# DEC-20261218-75eb7e The page follows changes over server-sent events, read by `fetch`

**Kind** ADR

**Status** active

**Who** The maintainer committed it on branch feat/live-page (38f4fc3, 75a2b1c, 222f9fe). The commits do not say who first proposed it.

**When** 2026-10-03

**What** The page learns of a change through `GET /api/events`, a server-sent event stream read with `fetch`. The server polls file metadata every 2 s, the event only says something changed, and the page reloads `/api/state`. One tab per browser holds the stream and relays it over a BroadcastChannel.

**Why** Data only flows one way, and the hand-written listener can hold a plain response open, where a WebSocket needs its own handshake (SHA-1, which remuda does not otherwise carry) and framing. Neither `EventSource` nor a browser WebSocket can send the `X-Remuda-Token` header, and a token in the query string is one the fragment was chosen to avoid. Polling needs no new dependency and sees a store on any filesystem. A stream per tab would use up the browser's few connections per host.

**Where** `src/serve.rs#watch` `src/http.rs#follow` `web/src/sse.ts#frames` `web/src/api.ts#follow`

**Tests** `src/http.rs#an_event_stream_says_when_the_store_or_the_snapshot_changes` `web/src/sse.test.ts`

**Evidence** Retired register entry of the same name, added in 222f9fe on 2026-10-03, pointing at brain/architecture/web.md.

**Revisit** If change notifications need to carry data, or inotify becomes available without a dependency.

**Alternatives** A WebSocket needs SHA-1 and framing. `EventSource` cannot send the token header. inotify needs a dependency and misses some filesystems.

**Consequences** Changes reach the page within about 2 s, and each event costs a reload of the full state.
