# DEC-20261226-aff1a5 Renew an expired active login on proxy demand

**Kind** Rule

**Status** active

**Supersedes** DEC-20261218-903240

**Who** The maintainer chose renewal immediately upon expiry. Codex retained the existing session checks, refresh opt-out and scoped routing boundary.

**When** 2026-12-26

**What** Unrestricted requests still follow the live login. Only an expired access token calls the host for renewal. The Remuda host serializes requests, rechecks expiry, and passes zero grace to active refresh. The proxy rereads the live credential before forwarding. Hosts without renewal still refuse expired logins.

**Why** A server may have no interactive CLI to renew its credentials. Waiting for the timer leaves requests failing. A restricted caller cannot cause rotations outside its grants.

**Where** `crates/remuda-proxy/src/provider.rs#Provider.expired_message` `crates/remuda-proxy/src/forward.rs#active` `crates/remuda-proxy/src/lib.rs#Backend.renew_expired` `src/serve.rs#renew_expired` `src/proxy/mod.rs#expired_message`

**Tests** `src/serve.rs#concurrent_proxy_requests_renew_once_without_the_timer_grace` `src/serve.rs#the_proxy_only_asks_for_sign_in_on_a_definitive_refusal` `src/proxy/mod.rs#the_active_login_is_spent_but_never_refreshed`

**Evidence** The maintainer explicitly removed the proxy grace period on 2026-12-26.

**Revisit** When provider locking or restricted refresh ownership changes.
