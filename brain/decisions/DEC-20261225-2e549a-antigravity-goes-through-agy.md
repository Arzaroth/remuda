# DEC-20261225-2e549a Antigravity goes through agy

**Kind** Rule

**Status** active

**Who** The maintainer asked for full `agy` support. Running `agy` for renewal and sign-in, writing both of its stores, and leaving `remuda run` out are Claude's defaults.

**When** 2026-12-25

**What** remuda keeps the login `agy` saves, whole, under the provider id `antigravity`. Renewal and sign-in run the installed `agy` in a private temporary home, with the keyring and its updater off. A switch writes the system keyring and the token file, with the marker each needs, and puts both back when one refuses. A session where `agy` would use a keyring remuda cannot reach refuses the switch and the sign-out. A shell watches over each temporary home and, when remuda is killed, stops `agy` and removes it. The account id is the Google address in lower case. `remuda run`, pins and routing refuse Antigravity.

**Why** Google's token endpoint wants the client secret `agy` ships, which is not ours to carry and would break when `agy` changes it. `agy` reads the keyring first and copies it over the file, so writing only the file would be undone at its next start. The tokens are opaque and the address is the only identity in the saved login. `agy` has no variable that moves its files, and moving `HOME` would also move git, ssh and the shell its agent runs.

**Where** `crates/remuda-core/src/antigravity.rs#refresh` `crates/remuda-core/src/antigravity.rs#begin_login` `crates/remuda-core/src/antigravity.rs#write_both` `crates/remuda-core/src/antigravity.rs#held` `crates/remuda-core/src/antigravity.rs#Running` `crates/remuda-core/src/antigravity.rs#Seat` `crates/remuda-core/src/keyring.rs#Keyring` `crates/remuda-core/src/ops.rs#sign_out` `crates/remuda-core/src/child.rs#spawn` `crates/remuda-core/src/paths.rs#gemini_home` `crates/remuda-core/src/lib.rs` `src/main.rs#PROVIDERS` `src/proxy/providers.rs`

**Tests** `crates/remuda-core/src/antigravity.rs#agy_renews_a_private_copy_and_leaves_nothing_behind` `crates/remuda-core/src/antigravity.rs#a_switch_writes_the_keyring_the_file_and_both_markers` `crates/remuda-core/src/antigravity.rs#a_keyring_that_refuses_the_switch_keeps_the_previous_login_everywhere` `crates/remuda-core/src/antigravity.rs#a_keyring_agy_reads_and_remuda_cannot_reach_refuses_a_switch_and_a_sign_out` `crates/remuda-core/src/antigravity.rs#a_keyring_login_that_changes_under_a_switch_or_a_sign_out_is_kept` `crates/remuda-core/src/antigravity.rs#a_switch_undone_leaves_the_file_as_untrusted_as_it_was` `crates/remuda-core/src/antigravity.rs#a_sign_out_that_uncovers_another_login_names_and_records_it` `crates/remuda-core/src/antigravity.rs#a_sign_in_goes_through_agy_and_takes_the_only_plan` `tests/cli.rs#a_renewal_cut_short_stops_agy_and_removes_its_copy_of_the_login` `crates/remuda-core/src/keyring.rs#a_password_goes_in_through_stdin_and_comes_back` `tests/cli.rs#an_antigravity_login_is_signed_in_switched_renewed_and_signed_out`

**Evidence** `agy` 1.6.2 was run on Linux on 2026-12-25 with synthetic logins, a stand-in for Google on the loopback, a private GNOME keyring and no route to the network. The built remuda imported, switched, renewed, signed in and signed out with it. A session left open through a switch renewed its own account several times, with tokens made to last 12 seconds, and never wrote over the new login. A keyring login without its marker was ignored. No real Google account was used, and nothing was run on macOS.

**Revisit** If `agy` gains a variable that moves its files, stops reading the token file under SSH, or renews without saving.

**Alternatives** Calling Google's token endpoint directly would be faster and need no `agy`, at the price of the secret. Signal handlers in place of the watching shell would miss SIGKILL and be global to a library. Refusing while `agy` runs is not needed, as it does not write the old login back.
