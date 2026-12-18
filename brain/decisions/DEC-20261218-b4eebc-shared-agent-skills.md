# DEC-20261218-b4eebc Agent skills are linked into .agents/skills

**Kind** Rule

**Status** active

**Who** The maintainer's shared new-repo template requires it. The maintainer applied it on branch chore/repo-baseline (577af7d).

**When** 2026-12-16

**What** The canonical skills live in `.claude/skills/`. `.agents/skills/brain` and `.agents/skills/release` are relative symlinks to them.

**Why** Agents that read `.agents/skills` find the same instructions as Claude Code without a second copy to drift, which the commit subject calls sharing agent instructions.

**Where** `.agents/skills/*` `.claude/skills/brain/SKILL.md`

**Tests** No automated check of the links; `.repo/baseline.json` and `.github/workflows/baseline.yml` keep the linked brain skill identical to the shared template.

**Evidence** Commit 577af7d 'share agent instructions and enforce mapped brain updates' on 2026-12-16. The new-repo skill says to link brain and release into `.agents/skills/` with relative symlinks.

**Revisit** If a supported agent host forbids symlinks, use short Markdown entry points instead, as the template allows.
