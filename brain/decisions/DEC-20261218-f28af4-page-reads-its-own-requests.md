# DEC-20261218-f28af4 The page reads its own requests

**Kind** ADR

**Status** active

**Who** Raised as issue #2 in a review round; the maintainer committed the fix in 476868c. The repository does not record who reported the issue.

**When** 2026-09-28

**What** `http.rs` reads requests itself: the head within a deadline and a 16 KiB cap, then the Host, Origin and token checks from the head alone, and only then a body of at most 64 KiB, with at most 32 connections at once and a 503 for the rest.

**Why** An HTTP library that reads a body before handing over the request lets anyone who can connect make remuda wait, and one that gives each connection a thread with no limit lets them exhaust it. The page needs a dozen routes on loopback.

**Where** `src/http.rs#serve` `src/http.rs#request` `src/http.rs#read_body` `src/http.rs#turn_away`

**Tests** `src/http.rs#a_request_that_may_not_be_served_is_refused_before_its_body` `src/http.rs#oversized_and_stalled_requests_are_cut_off` `src/http.rs#connections_past_the_limit_are_turned_away_not_queued` `src/http.rs#a_turned_away_client_that_keeps_sending_does_not_hold_the_door`

**Evidence** Retired register entry of the same name (01286a1, 2026-09-28). Commit 476868c replaced tiny_http and closes issue #2.

**Revisit** If the page needs routes a hand-written reader cannot serve safely.

**Alternatives** tiny_http read the body before remuda could check the head and gave every connection an unlimited pool thread.

**Consequences** remuda maintains its own HTTP reader, which the proxy listener reuses for heads and connection slots.
