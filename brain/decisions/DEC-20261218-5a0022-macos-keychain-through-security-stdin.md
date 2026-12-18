# DEC-20261218-5a0022 On macOS, Claude Code's Keychain item through `security` on stdin

**Kind** ADR

**Status** active

**Who** The maintainer committed it on branch feature/macos-keychain with a Claude co-author (93ca855, 745ef53). The commits do not say who first proposed it.

**When** 2026-11-12

**What** On macOS remuda reads and writes Claude Code's login Keychain item with `/usr/bin/security`, passing the password through `security -i` on stdin. An item too long for one command line goes to `.credentials.json` instead. When the Keychain is locked in this session and holds the item, remuda refuses and names `security unlock-keychain`; when it holds no such item, remuda reads the file as every Claude Code does.

**Why** Claude Code writes the item with `security`, so the item trusts that tool alone. A write from any other binary, Security.framework included, takes the item over: `security` then needs a prompt to read it and Claude Code loses its login. The `-w` and `-X` options take the password on the command line, which other users can read with `ps`. `security -i` reads one command line of 4096 bytes, about 3900 bytes of quoted JSON, and an item with many MCP logins can be longer; `.credentials.json` is the file Claude Code falls back to and moves back into the Keychain on its own next write. A Keychain locked in this session, as over SSH, cannot be read, so the login it holds cannot be synced back, and a Claude Code in the Mac's own session uses the item, so filing a switch over it would leave its rotated tokens out of the store.

**Where** `crates/remuda-core/src/keychain.rs#Keychain.write` `crates/remuda-core/src/keychain.rs#line` `crates/remuda-core/src/keychain.rs#locked` `crates/remuda-core/src/securestorage.rs`

**Tests** `crates/remuda-core/src/keychain.rs#the_real_keychain_takes_a_long_item_through_stdin_and_gives_it_back` `crates/remuda-core/src/keychain.rs#a_password_is_quoted_and_only_printable_ascii_is_taken` `crates/remuda-core/src/securestorage.rs#a_locked_keychain_holding_the_login_is_refused_and_one_without_it_reads_the_file` `tests/cli.rs#a_locked_keychain_holding_the_login_says_how_to_unlock_it`

**Evidence** Retired register entry of the same name, added in 745ef53 on 2026-11-12. `security -i` first appears in 93ca855 the same day.

**Revisit** If Claude Code stops writing its item with `security` or Apple lifts the 4096-byte interactive line limit.

**Alternatives** Security.framework takes the item over from Claude Code. `security -w` or `-X` expose the password to `ps`.

**Consequences** A large item lives in `.credentials.json` until Claude Code moves it back. A locked Keychain over SSH blocks a switch until it is unlocked.
