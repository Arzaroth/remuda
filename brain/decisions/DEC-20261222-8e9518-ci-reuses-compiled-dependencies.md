# DEC-20261222-8e9518 CI reuses compiled dependencies stored by master

**Kind** Rule

**Status** active

**Who** The maintainer asked for a CI performance audit aiming at half the time to a green PR without weaker checks. Claude chose the cache, its scope and the build settings.

**When** 2026-12-22

**What** The Rust jobs in `ci.yml` restore compiled third-party crates with `Swatinem/rust-cache`, pinned by commit. Only runs on `master` store them. Remuda's own crates are never stored. `CARGO_INCREMENTAL=0` and line-table debug info apply to CI alone. The release workflow restores nothing and compiles everything it ships.

**Why** Every job compiled the third-party crates again, which was most of its compile time. Storing from `master` alone keeps a pull request from planting an artifact another run would trust and keeps the entries within GitHub's 10 GB. Leaving the workspace out means a stale entry can only cost time. rust-cache removes the workspace's artifacts and unused crates before storing, which `actions/cache` would need our own script for.

**Where** `.github/workflows/ci.yml`

**Tests** `.github/workflows/release.yml` compiles the same tree with no cache on every release and rehearsal. `.repo/coverage` holds the coverage floor over the restored instrumented crates.

**Evidence** Over the 19 complete PR pipelines from 2026-12-18 to 2026-12-22 the median was 410 s, always ending with the macOS job at 396 s, 180 s of it compiling. Locally a build with the dependencies in place took a quarter of the CPU of a clean one. cargo-nextest was measured too and gained nothing (44 s against 42 s for `cargo test` on four cores), and it does not run doctests. The [testing page](../architecture/testing.md) describes the behaviour.

**Revisit** If the entries approach the storage limit, if restoring one costs more than compiling, or if rust-cache is no longer maintained.
