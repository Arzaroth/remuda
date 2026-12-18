# DEC-20261218-1ff313 A Claude login is an account in an organization

**Kind** ADR

**Status** active

**Who** The maintainer committed the fix on branch fix/claude-org-account-id with a Claude co-author (e768595). The commits do not say who first reported the merged accounts.

**When** 2026-12-09

**What** A Claude login is identified as `<accountUuid>__<organizationUuid>`, derived in Inferfolio so TokenGauge finds the live login the same way. Older sidecars move to the new id on the next sync. The usage page still names a login by the digest of its bare `accountUuid`, which TokenGauge recorded before.

**Why** One Claude account can hold a personal plan and a seat on a Team, each its own organization with its own tokens, plan and limits, and `oauthAccount` names the same `accountUuid` for both. Keying on it filed the second sign-in as the first, so the two shared one entry and TokenGauge one meter.

**Where** `crates/remuda-core/src/claude.rs#identity_of` `crates/remuda-core/src/store.rs#rekeyed` `crates/remuda-core/src/store.rs#before_organizations` `crates/remuda-core/src/store.rs#Store.rekey`

**Tests** `crates/remuda-core/src/store.rs#a_claude_sidecar_keyed_before_organizations_is_read_and_rewritten_under_its_organization` `crates/remuda-core/src/store.rs#only_a_claude_sidecar_naming_its_organization_is_rekeyed` `crates/remuda-core/src/ops.rs#a_refresh_that_answers_for_the_account_on_another_team_is_refused`

**Evidence** Retired register entry of the same name, added in e768595 on 2026-12-09 on branch fix/claude-org-account-id.

**Revisit** If Claude Code starts naming a distinct account id per organization.

**Alternatives** Keying on `accountUuid` alone was the previous behaviour and merged two logins into one entry and one meter.

**Consequences** Sidecars written before the change are rekeyed on the next sync, and the usage page keeps the bare-account digest for history TokenGauge already recorded.
