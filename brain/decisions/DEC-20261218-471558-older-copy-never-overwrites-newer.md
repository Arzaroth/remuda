# DEC-20261218-471558 An older copy never overwrites a newer one

**Kind** Rule

**Status** active

**Who** The maintainer documented the rule in 136e530. The commits do not say who first proposed it.

**When** 2026-09-28

**What** If the live login expires before the stored copy of the same account, the stored copy is kept and the live one is not copied back.

**Why** Tokens only move forward and the newer copy expires later. When a store was refreshed by a timer that could not see the live login, copying the live login back would replace a working refresh token with a spent one.

**Where** `crates/remuda-core/src/ops.rs#sync_live_files`

**Tests** `crates/remuda-core/src/ops.rs#an_older_live_copy_never_overwrites_a_newer_stored_one` `crates/remuda-core/src/session.rs#tokens_older_than_the_store_s_are_set_aside_not_dropped`

**Evidence** Retired register entry of the same name, added in 136e530 on 2026-09-28. The expiry comparison in `sync_live_files` dates from the provider refactor ef51ccd on 2026-09-27.

**Revisit** If a provider issues tokens whose expiry does not grow with each refresh.
