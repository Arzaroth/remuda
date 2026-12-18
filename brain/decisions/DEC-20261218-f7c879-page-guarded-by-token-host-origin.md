# DEC-20261218-f7c879 The page is guarded by a token, Host and Origin

**Kind** ADR

**Status** active

**Who** The maintainer committed it with the first page in bb9e84f and documented it in 7db12c0. The commits do not say who first proposed it.

**When** 2026-09-27

**What** `serve` requires the random token from the URL it prints in the `X-Remuda-Token` header, a `Host` naming its own listener, and no foreign `Origin`.

**Why** A page on any site can make the browser send requests to `127.0.0.1`, and DNS rebinding can make one look same-origin.

**Where** `src/serve.rs#App.check` `src/serve.rs#App.is_local` `web/src/api.ts#api` `web/src/token.ts#share`

**Tests** `src/serve.rs#only_a_local_request_carrying_the_token_is_served` `web/src/token.test.ts` covers how a tab gets the token from another tab.

**Evidence** Retired register entry of the same name (7db12c0, 2026-09-28), which points at brain/architecture/web.md. Commit f3c303f closes issue #42 by letting a new tab ask an open one for the token.

**Revisit** If the page is ever served beyond loopback.

**Alternatives** Relying on the loopback bind alone leaves the page open to any site the browser visits.

**Consequences** Every API call carries the token header, so the page cannot use `EventSource` or a browser WebSocket for events.
