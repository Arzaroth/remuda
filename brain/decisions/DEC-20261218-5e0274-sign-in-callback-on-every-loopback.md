# DEC-20261218-5e0274 The sign-in callback holds its port on every loopback and only its own state ends it

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch feature/v0.1.0 (d573565) and moved the listener into its own module in f353496. The commits do not say who first proposed it.

**When** 2026-09-28

**What** The callback listener binds the port on 127.0.0.1 and, when present, ::1, drawing another ephemeral port when either is taken. It drops connections it cannot read, with a short timeout and a capped request line, answers a callback with another attempt's state with a 400 and keeps waiting, ends only on this attempt's state, and waits up to 10 minutes.

**Why** The redirect names localhost, which a browser may resolve to either address, and a port left free on one of them is a port another local user could answer on. A browser's speculative connection sends nothing or nonsense, and giving up on it, or on a foreign state, ended sign-ins that were still valid. A moment's wait for a port a cancelled attempt still holds lets a sign-in restarted from the page work.

**Where** `crates/remuda-core/src/callback.rs#Callback.bind` `crates/remuda-core/src/callback.rs#Callback.wait` `crates/remuda-core/src/callback.rs#read_request`

**Tests** `crates/remuda-core/src/codex.rs#the_callback_answers_on_both_loopbacks` `crates/remuda-core/src/codex.rs#a_callback_port_held_on_the_ipv6_loopback_is_taken` `crates/remuda-core/src/codex.rs#stray_connections_do_not_end_the_wait_and_a_refusal_does` `crates/remuda-core/src/claude.rs#a_refused_callback_ends_the_sign_in_and_says_why` `crates/remuda-core/src/callback.rs#a_cancel_ends_the_wait_while_connections_are_queued`

**Evidence** Commit d573565 on 2026-09-28 ('stray connections cannot end or stall a sign-in') gives the reasons. brain/features/sign-in.md describes the per-CLI behaviour.

**Revisit** If a provider stops requiring a localhost redirect.
