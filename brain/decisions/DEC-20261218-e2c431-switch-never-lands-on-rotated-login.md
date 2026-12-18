# DEC-20261218-e2c431 A switch never lands on a login the CLI just rotated

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch fix/review-issues and documented it in 1bacd3e. The commits do not say who first proposed it.

**When** 2026-09-29

**What** `install` writes the credentials only while the live login is still the one the switch synced. When it moved, `switch` syncs the new tokens back before trying again.

**Why** Retrying the edit is right for `.claude.json`, but for the credentials it would re-apply the switch on top of a refresh token the CLI had just rotated, dropping it while the store holds the spent one.

**Where** `crates/remuda-core/src/ops.rs#switch_when` `crates/remuda-core/src/provider.rs#Provider.install`

**Tests** `crates/remuda-core/src/ops.rs#an_install_refuses_a_live_login_that_moved_and_undoes_its_first_half` `crates/remuda-core/src/ops.rs#a_sign_out_refuses_a_live_login_that_moved`

**Evidence** Retired register entry of the same name, added in 1bacd3e on 2026-09-29.

**Revisit** If a CLI offers an atomic way to hand it a login.
