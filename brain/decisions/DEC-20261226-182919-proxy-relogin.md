# DEC-20261226-182919 Allow a proxy key to renew a verified account

**Kind** ADR

**Status** active

**Who** The maintainer approved same-account renewal behind an opt-in switch per key. Codex chose a ten-minute window to finish, one pending request per key and a 16 KiB request limit.

**When** 2026-12-26

**What** Require TLS on non-loopback connections for `POST /remuda/v1/login`. A key with remote sign-in enabled can start a browser or device login only for an existing verified account it can monitor. Bind the pending grant to that key. Recheck permissions before finishing and under the store lock before saving. The server exchanges the code and returns only outcome flags (DEC-20261226-680fbb). A different account, concurrent replacement, session conflict or revoked permission stops the save.

**Why** Proxy keys are often installed in unattended clients. A holder should gain renewal authority only by explicit choice, without receiving provider credentials, adding a new account or switching the active CLI.

**Where** `src/proxy/settings.rs#Key` `src/proxy/mod.rs` `src/serve.rs` `src/serve/relogin.rs#remote_login` `crates/remuda-proxy/src/listen.rs#answer` `crates/remuda-proxy/src/lib.rs#Backend.relogin` `web/src/components/Proxy.tsx` `web/src/types.ts`

**Tests** `src/serve.rs#proxy_relogin_requires_the_same_key_and_account`

**Evidence** Maintainer's remote sign-in plan on 2026-12-26.

**Revisit** If users want a separate permission for each login on one key.

**Alternatives** Giving a client the remote page password would let it administer every login. Sending tokens back from the desktop would copy credentials to another machine.

**Consequences** API-key providers remain local. The server retains pending state in memory until completion, key revocation, replacement or expiry. Existing keys default to disabled.
