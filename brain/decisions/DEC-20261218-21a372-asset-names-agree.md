# DEC-20261218-21a372 The workflow, the installer and the updater agree on asset names

**Kind** Rule

**Status** active

**Who** The maintainer committed the checks with the first release workflow and updater (f8fcde3, d9c5026).

**When** 2026-09-25

**What** Tests in `project.rs` read the release workflow and the installer and hold them, and selvedge's download, to one archive name, a binary at the archive root, every unit shipped and installed, and a tag that matches the binary's version.

**Why** `--update` and `install.sh` download what the workflow publishes, so a rename in one place would break updates for every installed copy; the tests make that rename fail `cargo test` instead.

**Where** `src/project.rs#release_workflow` `scripts/install.sh`

**Tests** `src/project.rs#the_release_publishes_the_archive_this_binary_downloads` `src/project.rs#the_archive_carries_the_binary_at_its_root` `src/project.rs#the_installer_downloads_the_archive_the_release_publishes` `src/project.rs#every_unit_ships_in_the_archive_and_the_installer_installs_it` `src/project.rs#the_release_refuses_a_tag_the_binary_disagrees_with`

**Evidence** Commit d9c5026 on 2026-09-25: 'project.rs tests hold the workflow, the installer and the updater to the same asset name.' brain/architecture/distribution.md repeats it.

**Revisit** If releases move off GitHub Releases or selvedge changes its asset naming.
