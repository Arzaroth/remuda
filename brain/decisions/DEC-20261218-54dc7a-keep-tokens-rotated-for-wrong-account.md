# DEC-20261218-54dc7a Tokens rotated for the wrong account are kept

**Kind** Rule

**Status** active

**Who** The maintainer committed it in 06a8f7f and documented it in 136e530. The commits do not say who first proposed it.

**When** 2026-09-28

**What** A refresh whose answer names another account than the credential's is not saved there. The new tokens go to a hidden `.set-aside-...` file in the store.

**Why** The server has already spent the old refresh token, so the new tokens are the only copy. Saving them under the wrong credential would corrupt it, and dropping them would lose a working login.

**Where** `crates/remuda-core/src/store.rs#Store.set_aside` `crates/remuda-core/src/ops.rs#refresh_entry` `crates/remuda-core/src/ops.rs#heal`

**Tests** `crates/remuda-core/src/ops.rs#a_refresh_that_answers_for_another_account_is_refused` `crates/remuda-core/src/ops.rs#a_refresh_whose_profile_names_another_account_is_refused` `crates/remuda-core/src/session.rs#another_account_s_tokens_are_set_aside_and_unconfirmed_ones_wait`

**Evidence** Retired register entry of the same name (136e530, 2026-09-28). Commit 06a8f7f 'tokens rotated for another account are kept aside' on the same day.

**Revisit** If set-aside files accumulate without being recovered, add a command that files them.
