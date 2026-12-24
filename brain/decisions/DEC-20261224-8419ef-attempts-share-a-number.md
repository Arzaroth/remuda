# DEC-20261224-8419ef The proxy numbers each client request and tells the host when it moves on

**Kind** Rule

**Status** active

**Who** The maintainer asked for a live view of the proxy's routing. The written brief asked for an id where the recorded fields cannot tie the attempts of one request together. The callback, the counter and holding a record until the next target is known are Claude's defaults.

**When** 2026-12-24

**What** Each inference request the proxy forwards gets a number from a counter that starts with the process. Backend::attempted hands the host an attempt's record with that number, whether another target was picked after it, and the time the attempt took alone. Its default calls Backend::record, so a host that only keeps records changes nothing. The record of an attempt that may be followed by another is held until the host has answered the next selection. The number stays out of the request log.

**Why** The attempts of one request share an arrival time and a key, and so can two requests that arrive together. The record's duration runs from the arrival of the request, so it grows with each attempt. Without waiting for the next selection, a refusal the client never sees could not be told from the answer it got.

**Where** `crates/remuda-proxy/src/lib.rs#Attempt` `crates/remuda-proxy/src/lib.rs#attempted` `crates/remuda-proxy/src/forward.rs#forward` `crates/remuda-proxy/src/forward.rs#Note`

**Tests** `crates/remuda-proxy/tests/attempts.rs` covers a request over three targets, a refusal with none left and eight requests at once. `crates/remuda-proxy/tests/host.rs` covers a host that only records.

**Evidence** The brief for the branch feature/live-traffic on 2026-12-24, and crates/remuda-proxy/src/journal.rs, where every attempt takes the arrival time of its request.

**Revisit** If the shared request record gains a field that ties attempts together.
