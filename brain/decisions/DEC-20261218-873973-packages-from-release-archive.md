# DEC-20261218-873973 Packages are made from the release archive

**Kind** ADR

**Status** active

**Who** The maintainer committed it on branch feature/packages (9a66aa6, 58cdc94, 725d3f2). The commits do not say who first proposed it.

**When** 2026-10-21

**What** The `.deb`, the `.rpm` and `remuda-bin` repackage the per-architecture release archive rather than building in each distribution. The binary is static musl. A package enables no unit, and its units run `/usr/bin/remuda`.

**Why** Every install method then runs the bytes `--update` would install, and CI needs no toolchain per distribution. That only works because the binary is static: the glibc build needed 2.39, and building it on an older runner only moves that floor. A package must not write into a home, and the timer needs `remuda ls` run first from the user's shell.

**Where** `packaging/nfpm.yaml` `packaging/arch/remuda-bin/PKGBUILD` `scripts/package.sh` `scripts/arch.sh` `scripts/check-package.sh` `.github/workflows/release.yml`

**Tests** `tests/packaging.rs#every_unit_is_in_the_deb_and_the_rpm_and_checked_there` `tests/packaging.rs#every_unit_runs_the_binary_the_packages_rewrite` `tests/packaging.rs#the_packages_carry_the_completions_the_archive_ships` `tests/packaging.rs#the_release_publishes_every_package_it_builds` `scripts/check-package.sh` runs in each distribution in the release workflow.

**Evidence** Retired register entry of the same name, added in 725d3f2 on 2026-10-21, pointing at brain/architecture/distribution.md.

**Revisit** If a distribution needs a package built from source in its own infrastructure.

**Alternatives** Building in each distribution needs a toolchain per distribution. A glibc build needed glibc 2.39.

**Consequences** Users enable the timer themselves after installing a package.
