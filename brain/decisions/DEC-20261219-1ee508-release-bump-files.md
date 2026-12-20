# DEC-20261219-1ee508 Release bump files

**Kind** Rule

**Status** active

**Who** The maintainer, while rolling out decision coverage.

**When** 2026-12-19

**What** A release bump edits the version in exactly two files, the manifest and the lockfile. Prepare the version commit on the release branch using the release skill and submit it through a ready PR. The changelog is narrative and needs no record. The release commit ends with a Decision line naming this record. A file that starts carrying the version joins this record and the release skill in the same branch.

**Why** A version bump changes no rule in the files it edits, yet the decision check asks every changed file for a record or a reason. Listing the bumped files once lets the release commit explain all of them with a single Decision line naming this record, and keeps the release skill and the check reading the same list.

**Where** `Cargo.toml` `Cargo.lock` `scripts/release.sh` `.claude/skills/release/SKILL.md`

**Tests** `src/project.rs#the_release_refuses_a_tag_the_binary_disagrees_with` checks the workflow refuses a mismatched version. `.repo/decisions.py` refuses a release commit that edits a file missing here.

**Evidence** The original script bumped these two files. DEC-20261220-50d1ad replaces its direct push with PR delivery. A simulated bump on 2026-12-19 failed the decision check on both without a Decision line.

**Revisit** If the version comes to live in a single file the others derive from at build time.
