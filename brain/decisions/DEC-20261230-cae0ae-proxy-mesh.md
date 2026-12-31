# DEC-20261230-cae0ae Proxy mesh

**Kind** ADR

**Status** active

**Who** The maintainer requested a localhost gateway, manual peers, one hop, capability discovery and configurable fallback. The implementing agent chose the permission boundary, wire paths, cache limits and the 120 second idle timeout.

**When** 2026-12-30

**What** Ordinary unrestricted loopback inference can use an ordered list of explicitly paired peers and local execution. Peer calls terminate at the receiver. Require a dedicated mesh grant on an existing proxy key, separately opt in to sharing destination names and never synchronize provider credentials. Keep scoped client keys local. Default to connection fallback only. Allow additional fallback on explicit pre-execution quota or availability declines.

**Why** A stable client endpoint supports both independent logins and a single credential owner. Keeping account selection on the executing host preserves scope, attribution and refresh ownership. An interrupted or ambiguous request may have spent tokens already.

**Where** `crates/remuda-proxy/src/lib.rs#Backend.mesh` `crates/remuda-proxy/src/listen.rs#answer` `crates/remuda-proxy/src/mesh.rs#Mesh` `crates/remuda-proxy/src/forward.rs#model_ids` `src/serve.rs#watch` `src/serve/mesh.rs#mesh_api` `src/serve/mesh.rs#dispatch` `src/serve/mesh/transport.rs#send` `src/watch.rs#origin` `src/watch/pin.rs#config` `src/proxy/settings.rs#registration` `src/routing/mod.rs#exhausted` `src/auto.rs#counted` `web/src/App.tsx` `web/src/hash.ts#parse` `web/src/components/Sidebar.tsx` `web/src/components/Proxy.tsx` `web/src/components/Mesh.tsx#Board` `web/src/components/mesh.css` `web/src/mesh.ts#preview` `brain/impact.json`

**Tests** `src/serve/mesh/tests.rs#the_first_event_arrives_before_the_provider_finishes_and_a_peer_never_relays` `src/serve/mesh/tests.rs#a_truncated_reply_or_canceled_client_cannot_replay_locally` `src/serve/mesh/tests.rs#refusal_requires_opt_in_and_explicit_preflight_evidence` `web/src/mesh.test.ts` `web/src/hash.test.ts`

**Evidence** Maintainer’s proxy mesh discussion and approved interactive sketch on 2026-12-30. DEC-20261218-05721b documents the cost of sharing rotating tokens.

**Revisit** When cross-host account policy can be proven equivalent or another selection strategy has a measured benefit.

**Alternatives** A central gateway requires changing client endpoints on outages. Copying rotating refresh credentials risks losing sessions. Transitive routing adds loops and obscures which machine executed a request.

**Consequences** The gateway can skip unsupported destinations using reports cached for 60 seconds with a 20 second refresh interval. Stale reports are unknown. A connection failure can mark a peer offline for ten seconds. The gateway bounds the wait for peer headers and each read individually so active streams can continue while stalled peers release listener slots. Only the executing host records provider usage. Local fallback needs a local login. Older versions restore the saved API proxy setting and ignore mesh routes. If local execution is forbidden, disable the API proxy before downgrading and keep it disabled on older versions.
