# DEC-20261218-93cfa0 Build from the committed lockfile, with the maintainer's crates pinned by tag

**Kind** Rule

**Status** active

**Who** The maintainer committed `Cargo.lock` with the skeleton (a34f25a) and `--locked` builds with the first CI (d9c5026). The commits do not say who first proposed it.

**When** 2026-09-25

**What** `Cargo.lock` is committed and every test, lint, coverage and release build passes `--locked`. selvedge and Inferfolio come from git and are pinned by tag; version bumps of them are separate commits.

**Why** Original reason for `--locked` unknown. The retired register records selvedge as 'pinned by tag', and DEC-0104 records the fleet goal that version changes are reviewed explicitly rather than arriving through an incidental resolution; `--locked` applies the same goal to crate dependencies.

**Where** `Cargo.toml` `Cargo.lock` `.repo/test` `.github/workflows/ci.yml`

**Tests** `.github/workflows/ci.yml` and `.github/workflows/release.yml` fail when `Cargo.lock` does not match the manifests, because they build in locked mode.

**Evidence** Commits a34f25a and d9c5026 on 2026-09-25. Later bumps such as 93fa523 'build(deps): inferfolio 0.2.0' and 1f1e126 'build(deps): selvedge 0.19.0' are their own commits.

**Revisit** If the maintainer's crates are published to crates.io.
