# DEC-20261218-3e23ab selvedge for updates, a curl installer for installs

**Kind** ADR

**Status** active

**Who** The maintainer committed it in the first update commit f8fcde3 and documented it in 7db12c0. selvedge is the maintainer's shared updater for TokenGauge and TailGauge.

**When** 2026-09-25

**What** Releases ship prebuilt archives, `install.sh` fetches them, and `remuda --update` uses selvedge pinned by tag. selvedge replaces the binary alone, and the new binary then updates the systemd units it carries.

**Why** Users do not have cargo. remuda has no desktop frontends, and the old binary cannot know the new units.

**Where** `src/main.rs#update` `src/main.rs#sync_units` `src/units.rs#sync` `scripts/install.sh`

**Tests** `tests/cli.rs#updating_is_a_flag_as_in_tokengauge_and_tailgauge` `tests/cli.rs#sync_units_rewrites_the_installed_units_and_reloads_systemd` `tests/install.rs#a_piped_install_lands_the_release_it_checked` `tests/install.rs#an_archive_that_does_not_match_its_checksum_installs_nothing`

**Evidence** Retired register entry of the same name (7db12c0, 2026-09-28). Commit f8fcde3 on 2026-09-25 added the update.

**Revisit** If remuda gains a frontend selvedge must update too, or a package manager becomes the main channel.

**Alternatives** Building with cargo needs a toolchain users lack.

**Consequences** The selvedge tag is bumped deliberately, and units change only after the new binary runs once.
