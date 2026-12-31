# DEC-20261231-69e5e1 Proxy attribution

**Kind** ADR

**Status** active

**Who** The maintainer requested cross-client reconciliation, alias history and application reporting. The agent chose fixed client labels and session digests.

**When** 2026-12-31

**What** Journal the scoped alias and recognized client for each attempt, plus a digest when a session header is present. Retain the resolved target.

**Why** TokenGauge needs a shared identifier and the route actually used, including when a policy falls back.

**Where** `crates/remuda-proxy/src/forward.rs#client_attribution` `crates/remuda-proxy/src/lib.rs#journal` `src/serve.rs#journal` `Cargo.toml` `Cargo.lock` `crates/remuda-core/Cargo.toml` `crates/remuda-proxy/Cargo.toml`

**Tests** `crates/remuda-proxy/src/forward.rs#client_labels_and_session_digests_exclude_header_values` `crates/remuda-proxy/tests/attempts.rs`

**Evidence** Inferfolio provides optional attribution alongside the original request record.

**Revisit** When more clients report stable request IDs or new header formats.

**Alternatives** Saving the full user agent or client headers could expose private data.

**Consequences** The default callback passes requests to existing hosts. Unknown clients can be grouped by alias or key on the reader.
