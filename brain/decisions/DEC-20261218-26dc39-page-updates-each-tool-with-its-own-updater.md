# DEC-20261218-26dc39 The page updates each tool with that tool's own updater

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch feature/versions-page (af7c513). The commits do not say who first proposed it.

**When** 2026-11-02

**What** The Versions view updates remuda with selvedge's apply, as `remuda --update` does, then syncs the units, and TokenGauge with `tokengauge --update`. A binary a package manager owns gets no Update button. A remuda update made under the service hands its token to the restart, so the page stays signed in. GitHub is asked at most every 15 minutes unless the user checks.

**Why** `tokengauge --update` refreshes TokenGauge's own frontends and daemon, which remuda does not know. A packaged binary belongs to its distribution, as selvedge's owner check reads it.

**Where** `src/versions.rs#update_remuda` `src/versions.rs#update_tokengauge` `src/versions.rs#packaged` `src/versions.rs#check`

**Tests** `src/versions.rs#an_older_install_gets_the_notes_of_every_newer_release` `src/versions.rs#github_out_of_reach_still_reports_what_is_installed` `src/versions.rs#tokengauge_is_read_from_its_version_flag` `src/served.rs#a_handed_off_restart_keeps_the_token_once`

**Evidence** Commit af7c513 on 2026-11-02 describes the endpoints, the 15 minute cache and the token hand-off. brain/features/web-page.md describes the Versions view.

**Revisit** If TokenGauge and remuda move to one shared updater.
