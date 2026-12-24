# DEC-20261218-376ba3 TokenGauge reads the store, remuda writes it

**Kind** ADR

**Status** active

**Who** TokenGauge's ADR 0003 defines the store as a contract. The maintainer recorded remuda's side in 7db12c0. The banked reset exception was added on a later branch whose proposer is not recorded.

**When** 2026-09-28

**What** remuda owns every write to the store and TokenGauge only reads it. The page shows usage by reading TokenGauge's snapshot, never by calling a usage endpoint, and after a refresh or a switch remuda only asks TokenGauge's daemon through its socket to fetch sooner. Spending a Claude banked reset is the one exception: right before the POST remuda asks the usage endpoint itself which grant the server would accept now. When that answers 429, it takes the grant the snapshot names, under the limits of [DEC-20261224-6b2985](DEC-20261224-6b2985-reset-names-its-grant.md).

**Why** Exactly one process then refreshes a stored token, TokenGauge stays the one process fetching usage, and remuda needs no usage client of its own. The snapshot may be minutes old, and spending the wrong grant, or one already gone, wastes a click at best and a reset at worst.

**Where** `crates/remuda-core/src/store.rs#Store.write_pair` `src/gauge.rs#nudge` `src/gauge.rs#load` `crates/remuda-core/src/claude.rs#selected_grant` `crates/remuda-core/src/claude.rs#redeem_reset`

**Tests** `src/gauge.rs#a_nudge_sends_the_daemon_a_refresh_and_waits_for_its_ack` `tests/cli.rs#use_and_a_refresh_that_refreshed_ask_tokengauge_to_fetch_now` `crates/remuda-core/src/claude.rs#only_a_grant_the_endpoint_would_accept_now_is_spent` `src/serve.rs#a_reset_the_endpoint_would_refuse_is_never_asked_for`

**Evidence** Retired register entry of the same name (7db12c0, 2026-09-28), citing TokenGauge's ADR 0003.

**Revisit** If TokenGauge starts writing tokens. It has named grant ids in its snapshot since DEC-20261224-6b2985, which kept the live request first.

**Alternatives** A usage client in remuda would make two processes fetch usage. Trusting the snapshot for every banked reset can spend a grant the server no longer accepts.

**Consequences** The sidecar layout is shared with TokenGauge and changes need coordination. The page has no usage figures without TokenGauge.
