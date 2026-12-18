# DEC-20261218-89a171 The store lock is never held across a wait on the user

**Kind** Rule

**Status** active

**Who** The maintainer committed the fix in 702a661 on 2026-09-27 and documented it in 7db12c0. The commits do not say who first proposed it.

**When** 2026-09-27

**What** Every command holds `<store>/.lock` while it reads and writes, but `login` takes it only to save and re-checks the name then.

**Why** A sign-in waits minutes on the browser, and the refresh timer would stall behind it.

**Where** `src/commands.rs#login` `crates/remuda-core/src/store.rs#Store.lock` `crates/remuda-core/src/fsx.rs#lock_within` `crates/remuda-core/src/capture.rs#save_login`

**Tests** `crates/remuda-core/src/fsx.rs#a_held_store_lock_is_waited_for_and_given_up_on` covers the lock wait. No test holds a sign-in open against the timer.

**Evidence** Retired register entry of the same name (7db12c0, 2026-09-28). Commit 702a661 'take the store lock only to save' on 2026-09-27.

**Revisit** If sign-in becomes asynchronous inside `serve` only.
