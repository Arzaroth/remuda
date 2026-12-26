# DEC-20261220-50d1ad Review and delivery

**Kind** Rule

**Status** superseded

**Supersedes** DEC-0103 DEC-20261218-549367

**Who** The maintainer requested PR delivery and autonomous fixes even when automated review has finished.

**When** 2026-12-20

**What** Require a ready PR on the GitHub mirror before integrating on Forgejo. Use hosted OCR alone, with an initial review and at most one delta. Verify the publisher report, current baseline and CI. Retire direct publication by making `scripts/release.sh` exit with an error before any Git operation and point to the release skill. Require release notes before the version bump, deliver it through a PR and tag the verified integration. A workflow-only fix can run from master against the original tag after PR review. Any change to inputs read from the tag requires a new patch release. Include changes since the last published release in the replacement notes, including those from skipped versions. Count OCR attempts, including failures, separately from fixes and incidental third-party bot reactions. Continue fixing verified defects, especially High and Critical findings. Verify corrections against the last reviewed commit and retain required checks and approvals.

**Why** Direct delivery can bypass the reviewer. Limiting repairs can leave a confirmed blocker in the final change. Checking corrective commits directly avoids another model pass.

**Where** `AGENTS.md`, `.claude/skills/release/SKILL.md`, `GUIDE.md`, `brain/architecture/distribution.md`, `scripts/release.sh`, `.github/workflows/release.yml`

**Tests** `src/project.rs#the_retired_publisher_refuses_before_running_tools` verifies that the legacy command fails with release guidance even without tools on PATH. `mise-tasks/gate` checks the committed change against its base. The delivery agent must separately verify review history, the corrective diff and required checks.

**Evidence** On 2026-12-20 the maintainer reported direct pushes and agents stopping after a second review. The shared babysit-pr skill coordinates fixes per head.

**Revisit** When the review provider, branch policy or required checks change.
