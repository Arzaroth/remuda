# DEC-20261226-8127c3 GitHub primary

**Kind** ADR

**Status** active

**Supersedes** DEC-20261220-50d1ad

**Who** The maintainer chose GitHub as primary and retained Arzaroth ownership.

**When** 2026-12-26

**What** Open a ready PR for each topic branch and merge through GitHub after verification. Publish release tags on GitHub from the verified integration. Forgejo pulls a read-only copy every eight hours. Use hosted OCR alone, with an initial review and at most one delta. Verify the publisher report, current baseline and CI. Retire direct publication by making `scripts/release.sh` exit with an error before any Git operation and point to the release skill. Require release notes before the version bump, deliver it through a PR and tag the verified integration. A workflow-only fix can run from master against the original tag after PR review. Any change to inputs read from the tag requires a new patch release. Include changes since the last published release in the replacement notes, including those from skipped versions. Count OCR attempts, including failures, separately from fixes and incidental third-party bot reactions. Continue fixing verified defects, especially High and Critical findings. Verify corrections against the last reviewed commit and retain required checks and approvals.

**Why** Keeping reviews and merges on GitHub prevents a push mirror from overwriting merged changes. A delayed backup can sync independently of CI and release publication.

**Where** `AGENTS.md`, `.claude/skills/release/SKILL.md`, `brain/architecture/distribution.md`, `scripts/release.sh`

**Tests** `src/project.rs#the_retired_publisher_refuses_before_running_tools` verifies that the retired publisher refuses to run even with an empty tool directory. `mise-tasks/gate` validates the committed branch. Verify the merged commit on GitHub and compare the refs after Forgejo syncs.

**Evidence** On 2026-12-26 the branch and tag refs matched at cutover and the Forgejo push mirror was retired.

**Revisit** If repository ownership or the review host changes.

**Alternatives** Keeping Forgejo writable requires coordinating merges on two hosts.

**Consequences** Before using an existing checkout, follow [GitHub origin](../../AGENTS.md#github-origin) to migrate and verify both fetch and push URLs. An explicit push URL can still target Forgejo after the fetch URL changes. Push topic branches and authorized release tags to GitHub origin. Keep Forgejo Actions off.
