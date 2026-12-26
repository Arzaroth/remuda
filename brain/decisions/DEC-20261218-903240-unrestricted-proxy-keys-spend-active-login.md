# DEC-20261218-903240 Unrestricted proxy keys spend the active login without refreshing it

**Kind** Rule

**Status** superseded

**Who** The maintainer committed the proxy rule on branch feature/proxy (c5f20f4) and narrowed it to unrestricted keys on branch feature/routing (6b352c7). The commits do not say who first proposed it.

**When** 2026-10-21

**What** An unrestricted request through the proxy uses the login `remuda use` made live, read again on every request, and never refreshes it. An expired access token is refused with a 401 saying to run the CLI or switch, and `refresh` renews it once the grace has passed.

**Why** Switching a CLI then switches its clients too, and there is no second active login to keep in step. The CLI holds that refresh token, and a refresh behind its back would leave it holding a dead one.

**Where** `crates/remuda-proxy/src/forward.rs#active` `crates/remuda-proxy/src/provider.rs#Provider.expired_message` `src/proxy/mod.rs`

**Tests** `src/proxy/mod.rs#the_active_login_is_spent_but_never_refreshed` `src/proxy/mod.rs#claude_requests_go_out_on_the_active_login_as_claude_code`

**Evidence** Retired register entry of the same name, which replaced 'The proxy spends the active login and never refreshes it' (c5f20f4, 2026-10-21) in 6b352c7 on 2026-12-13. It refers to 'Refresh the active credential only once it has been expired a while'.

**Revisit** If a stalled proxy client proves more costly than managing a second login per CLI.

**Alternatives** Pinning the proxy to a stored, inactive login it could refresh never stalls, but is a second active login per CLI to manage.
