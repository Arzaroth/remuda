# DEC-20261218-738f4b On macOS the services are LaunchAgents the binary writes itself

**Kind** ADR

**Status** active

**Who** The maintainer committed it on branch feature/macos-launchd with a Claude co-author (a6cd282). The commits do not say who first proposed it.

**When** 2026-11-12

**What** On macOS `serve` and the refresh run as LaunchAgents in ~/Library/LaunchAgents that `remuda sync-units` writes and bootstraps in the user's GUI domain, mirroring the systemd units: the refresh every 1800 seconds, serve restarted after a failure, both with `REMUDA_SERVICE=1` and the installing shell's directory variables, written absolute. A relative `CLAUDE_CONFIG_DIR` stops `sync-units`. A loaded timer is booted out only while holding the lock of the store it refreshes.

**Why** macOS has no systemd user manager. launchd starts an agent in /, so a relative directory would mean something else, and Claude Code names its Keychain item after `CLAUDE_CONFIG_DIR` as written, which an agent run from / cannot both keep and resolve. A bootout must never cut a refresh before it saves the tokens it rotated.

**Where** `src/launchd.rs#plist` `src/launchd.rs#install` `src/launchd.rs#reload` `src/launchd.rs#relative_claude_dir` `src/launchd.rs#loaded_store`

**Tests** `src/launchd.rs#serve_s_plist_runs_the_installed_binary_with_the_shell_s_directories` `src/launchd.rs#the_refresh_runs_every_half_hour` `src/launchd.rs#only_installed_agents_that_differ_are_rewritten` `tests/cli.rs#sync_units_refuses_a_relative_claude_config_dir` `tests/cli.rs#the_timer_is_replaced_only_once_the_store_it_refreshes_is_free`

**Evidence** Commit a6cd282 on 2026-11-12. The store-lock bootout came from a review round in 28debaf on 2026-11-15. brain/architecture/macos.md, Services.

**Revisit** If remuda is packaged for Homebrew with its own service definitions.

**Alternatives** The commits record none; the systemd units used on Linux do not exist on macOS.

**Consequences** Installing needs someone logged in to the Mac's desktop, and the binary owns the plist contents.
