---
name: release
description: Cut a remuda release, the whole shebang - docs sweep (CHANGELOG, README, brain, the TokenGauge store contract), then a version PR and a tag on its integrated commit, then watch the Release workflow until the GitHub release has both archives and the installer can fetch it. Use when the user says "cut a release", "release", "tag vX.Y.Z", or "the whole release shebang".
---

# Release shebang

The release tag starts publication. Verify the integrated commit first.

## 1. Pre-flight

- Check both URLs using [GitHub origin](../../../AGENTS.md#github-origin).
  Fetch `origin/master` and start a clean Worktrunk release branch from it.
- Anything still on a feature branch is not in this release: finish it first
  (the **babysit-pr** skill) or leave it out on purpose.
- For a new release, choose an unused version above the existing tags on
  origin in this release line, including any failed attempts. Pick a minor
  bump for a new command, provider or user-visible behaviour, and a patch
  for fixes. While on 0.x, a breaking store change gets a minor bump and
  a changelog entry.
- Use `gh release list -R Arzaroth/remuda` to identify the last published
  release in this line. Confirm it shipped its assets and set `published_tag`
  to its tag. A newer Git tag alone does not establish publication.

## 2. Docs sweep

For a first publication, review the entire history and current tree.
Otherwise, fetch the published tag and review the changes since then.

```bash
git fetch origin tag "${published_tag:?set the last published tag}" || exit 1
git diff "$published_tag"..HEAD
git log "$published_tag"..HEAD --oneline
```

- **CHANGELOG.md** must cover every user-visible change since the last
  published release. If a tag never shipped, carry its still-relevant changes
  forward into `[Unreleased]` along with the fix. Name each skipped version,
  deduplicate entries and omit reverted changes. The workflow extracts only
  the new version's section, so a reference to the old notes is insufficient.
- **README.md**: the commands table, the install flags, the store layout, and
  the Caveats line naming the Claude Code / codex-cli versions the OAuth
  constants came from.
- **brain/**: every doc a change made wrong is fixed (the **brain** skill has
  the checklist). The features and architecture indexes list what shipped.
- **The TokenGauge contract**: if the store layout or sidecar keys changed,
  TokenGauge's `docs/adr/0003-credentials-under-a-provider.md` must say the
  same. A mismatch there breaks TokenGauge's reader without any error.
- **Dependencies**: review `Cargo.toml` over the same range. A new dependency
  needs no docs entry, but check it builds on both release runners as a static
  musl binary (anything linking C is the risk; rustls is fine, native-tls is
  not). A pull request touching `Cargo.toml` or `Cargo.lock` rehearses the
  release, so its Release run is the check.
- Commit the sweep as `[<branch>] docs(release): ...`.

## 3. Prepare the version PR and publish the tag

The retired `scripts/release.sh` command always fails. Before editing
versions, stop if `[Unreleased]` is missing or has no entries. Headings
alone do not count. Check the release notes against the merged changes.

```bash
awk '
  /^## \[Unreleased\][[:space:]]*$/ { pending = 1; next }
  pending && /^## / { exit }
  pending && /^-[[:space:]]+[^[:space:]]/ { entry = 1 }
  END { exit !entry }
' CHANGELOG.md || { echo "Missing entries under [Unreleased]" >&2; exit 1; }
```

Promote `[Unreleased]` into `## [x.y.z] - <UTC date>`, keep a fresh
Unreleased section, set the workspace version in Cargo.toml and refresh
Cargo.lock with `cargo update -q -p remuda --offline`.
Commit as `[<branch>] chore(release): x.y.z` with
`Decision: DEC-20261219-1ee508` from the
[release bump record](../../../brain/decisions/DEC-20261219-1ee508-release-bump-files.md).
Check formatting, clippy with warnings denied, locked tests and
`cargo run -q --locked -- --version`. Run `BASE_REF=origin/master mise run gate`.

Use babysit-pr to push the release branch to origin and open a ready PR
on GitHub. Wait for CI, hosted OCR and required approvals.
Merge under AGENTS.md. Set `merge_sha` to the full merge commit SHA from
the merged GitHub PR. Fetch master and verify that it contains that commit.

```bash
git fetch origin refs/heads/master:refs/remotes/origin/master || exit 1
git merge-base --is-ancestor "${merge_sha:?set the verified PR merge SHA}" origin/master || exit 1
git show "$merge_sha:Cargo.toml"
git show "$merge_sha:CHANGELOG.md"
```

Check the version and release notes at that SHA. Even if master has advanced,
create the annotated `vx.y.z` tag at `"$merge_sha"` and push only that tag
to origin.

## 4. Watch the Release workflow

```bash
run=$(gh run list -R Arzaroth/remuda --workflow Release --limit 1 --json databaseId --jq '.[0].databaseId')
gh run watch "$run" -R Arzaroth/remuda --exit-status
gh release view v<x.y.z> -R Arzaroth/remuda --json assets --jq '.assets[].name'
```

Expect, per architecture, `remuda-v<x.y.z>-linux-<arch>.tar.gz`,
`remuda_<x.y.z>_<amd64|arm64>.deb`, `remuda-<x.y.z>-1.<arch>.rpm` and
`remuda-bin-<x.y.z>-1-<arch>.pkg.tar.zst` with its `.sig`; then
`remuda-v<x.y.z>-pkgbuild.tar.gz`, `remuda-release-key.asc`, `SHA256SUMS` and
`SHA256SUMS.asc`. The verify job has already installed every package on a
clean distribution before publish ran.

If publication fails, inspect the failed job and check whether any assets
were published. Never move a published tag. The workflow checks out the
requested tag even when dispatched from master.

- For a transient runner or network failure, retry the failed jobs for
  the same tag once the cause clears.
- For a workflow-only defect, merge the workflow fix through a reviewed
  PR. If all inputs read from the tag remain valid, dispatch the corrected
  workflow from master with the original tag as its `tag` input.
- If any input read from the tag needs a fix, including source, manifests,
  packaging scripts or release notes, merge the fix through a reviewed PR.
  Prepare a new patch release with its own version PR and tag. Repeat the
  docs sweep from the last published release to include changes that never
  shipped. This applies even when the workflow also needs a fix.

## 5. Verify it installs

Install into a throwaway home, so nothing touches the real `~/.local/bin` or
timers:

```bash
tmp=$(mktemp -d)
curl -fsSL https://raw.githubusercontent.com/Arzaroth/remuda/master/scripts/install.sh \
  | HOME="$tmp" bash -s -- --no-timer --no-completions
"$tmp/.local/bin/remuda" --version       # remuda <x.y.z>
rm -rf "$tmp"
```

If the user wants their own install upgraded: `remuda --update`, then
`remuda --version`.

## Done when

The tag is pushed, the release has every asset above, the throwaway install reports
the new version, and `CHANGELOG.md` has a dated section for it. Report the
version and the release URL.
