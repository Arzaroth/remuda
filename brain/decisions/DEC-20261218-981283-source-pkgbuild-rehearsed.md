# DEC-20261218-981283 The source PKGBUILD is built in CI but only remuda-bin ships

**Kind** Rule

**Status** active

**Who** The maintainer committed both PKGBUILDs on branch feature/packages (58cdc94). The commits do not say who asked for a source package.

**When** 2026-10-21

**What** `packaging/arch/remuda/PKGBUILD` builds remuda from the tag's source tarball. The release's arch-source job builds it to prove it, but only `remuda-bin`'s packages are published; both rendered PKGBUILDs ship in the pkgbuild tarball for `makepkg`.

**Why** Reason for offering a source package unknown; the README offers it to Arch users who build with makepkg. Building it in CI keeps it from rotting, and publishing only the repackaged binary keeps every published package on the bytes `--update` installs, as DEC-20261218-873973 requires.

**Where** `packaging/arch/remuda/PKGBUILD` `scripts/arch.sh`

**Tests** The arch-source job in `.github/workflows/release.yml` builds the source PKGBUILD on every release and rehearsal.

**Evidence** Commit 58cdc94 'Arch packages, from the release archive and from source' on 2026-10-21. brain/architecture/distribution.md, job 3.

**Revisit** If the package is submitted to the AUR.
