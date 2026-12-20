# DEC-20261218-549367 One script bumps, gates and tags a release

**Kind** Rule

**Status** superseded

**Who** The maintainer committed the script on branch feature/v0.1.0 (5a11792). The commits do not say who first proposed it.

**When** 2026-09-28

**What** `scripts/release.sh <x.y.z>` runs only on a clean `master` level with origin. It moves `[Unreleased]` into a dated section, bumps `Cargo.toml` and `Cargo.lock`, runs the gate, commits, tags `vx.y.z` and pushes; a failing gate undoes the bump. The tag push starts the release workflow.

**Why** A tag is never moved, so the checks must pass before the tag exists, and the changelog section becomes the release notes.

**Where** `scripts/release.sh` `.github/workflows/release.yml`

**Tests** `src/project.rs#the_release_refuses_a_tag_the_binary_disagrees_with` checks the workflow refuses a mismatched version. `.repo/lint` shellchecks the script.

**Evidence** Commit 5a11792 on 2026-09-28 describes the gate and the undo. brain/architecture/distribution.md describes the flow and the release skill uses it.

**Revisit** If releases move to a hosted release tool.
