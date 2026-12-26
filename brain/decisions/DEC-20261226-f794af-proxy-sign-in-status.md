# DEC-20261226-f794af Read sign-in status through the proxy

**Kind** ADR

**Status** active

**Who** The maintainer chose the existing proxy port and approved restricting visibility to a key's grants. Codex chose the versioned path and a two-second store lock deadline.

**When** 2026-12-26

**What** An authenticated GET to `/remuda/v1/logins` returns the provider, login name, state and refresh deadline. Unrestricted keys see the stored logins of served providers. For each scoped alias, intersect its policy with the key policy, match the target provider and require a verified account identity. Include expired permitted logins. Recheck the key under the store lock. Never sync, refresh, make a profile request or include identity details in this reply.

**Why** A desktop can monitor the same logins it relies on without a second port, remote page password or copies of provider credentials. A login remains worth monitoring when its access token expires.

**Where** `crates/remuda-proxy/src/lib.rs#Backend.login_status` `crates/remuda-proxy/src/listen.rs#answer` `src/serve.rs#login_status` `src/proxy/scoped.rs#visible_logins` `src/routing/mod.rs#Grants.permits_account`

**Tests** `src/serve.rs#proxy_login_status_exposes_only_permitted_names_and_deadlines`

**Evidence** Maintainer's choice to reuse the existing proxy port on 2026-12-26.

**Revisit** If users need to delegate monitoring without granting inference access.

**Alternatives** SSH requires unattended authentication. The remote management page gives access to unrelated settings.

**Consequences** Existing proxy clients can read the names of logins in their scope. The endpoint inherits proxy transport and authentication. The standalone library defaults to 404.
