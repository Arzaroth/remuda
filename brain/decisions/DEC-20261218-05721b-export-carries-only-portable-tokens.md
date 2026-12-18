# DEC-20261218-05721b Another machine gets only tokens two machines can share

**Kind** ADR

**Status** active

**Who** The maintainer committed it on branch feature/export with a Claude co-author (b0baf70). The commits do not say who first proposed it.

**When** 2026-11-10

**What** `remuda export` carries byte for byte only the logins whose tokens work from two machines at once (API keys, Cursor) and lists the others, whose refresh is single use, by provider, name, account, email and label for `restore` to sign in again. `--move` carries a login's tokens and removes it here, unless it is in use or its credential changed after the bundle read it. The bundle also carries `config.toml`, the proxy settings without client keys and TokenGauge's fleet export, never the log, ledger, records or set-aside files. `restore` keeps what this machine has unless `--force`, never replaces the login in use, and sets aside any tokens it does not store.

**Why** Two machines holding one refresh token race, and the first refresh signs the other out; Grok's server treats a second use after about a minute as theft and revokes both. A client key points at one host. A moved login's carried tokens may be their only copy, and a running `serve` may have refreshed the login while the other side typed the code.

**Where** `src/export.rs#build` `src/export.rs#drop_moved` `src/export.rs#restore` `src/export.rs#refuse_replacing` `src/export.rs#set_aside_carried` `crates/remuda-core/src/provider.rs#Provider.portable`

**Tests** `src/export.rs#keys_go_as_their_files_and_single_use_logins_as_a_list` `src/export.rs#a_moved_login_carries_its_tokens_and_the_one_in_use_is_refused` `src/export.rs#a_moved_login_refreshed_after_the_bundle_read_it_stays` `src/export.rs#restore_force_keeps_the_login_in_use_here` `src/export.rs#the_proxy_goes_across_without_its_client_keys` `tests/cli.rs#export_seals_the_logins_and_restore_sets_another_machine_up`

**Evidence** Commit b0baf70 on 2026-11-10. brain/features/another-machine.md gives the reasons per login kind.

**Revisit** When hub and satellites, on the roadmap, keep machines in step.

**Alternatives** Copying every login's tokens lets two machines race on one single-use refresh token.

**Consequences** Claude Code, Codex, Grok and Kimi logins need a browser sign-in on the new machine, from any machine's browser.
