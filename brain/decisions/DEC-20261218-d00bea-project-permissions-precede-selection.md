# DEC-20261218-d00bea Project permissions precede selection

**Kind** ADR

**Status** active

**Who** The maintainer committed routing on branch feature/routing and documented the reasoning in 6b352c7. The commits do not say who proposed each constraint.

**When** 2026-12-13

**What** Routing grants account identities, not login names. Directory and remote matches intersect. Managed decisions stop when the eligible set runs out rather than falling back. An active login used by a restricted project runs in an isolated session. A scoped proxy key represents the client and constrains every alias target, a client-supplied project header has no authority, and only a temporary upstream refusal before any output permits fallback. The page's routing editor commits only complete, unambiguous group, policy and alias names, so a typed prefix never retargets existing grants.

**Why** Login names can be reused. A fork or a nested checkout must not cancel a work tree's restriction. Forced auto mode fallback would bypass the grant or the ceiling. Global switching could otherwise change a running project, and only the global CLI can renew that login, which limits the isolated session to the access token's lifetime. A PATH shim sees a launch directory, but an API request has no trustworthy working directory. A transport failure can follow a billable generation.

**Where** `src/routing/mod.rs#decide` `src/routing/mod.rs#grants` `src/routing/project.rs#matches` `src/routing/launch.rs#protect` `src/proxy/scoped.rs#choose` `crates/remuda-proxy/src/forward.rs#attempt` `src/shims.rs#install` `web/src/routing.ts#rename` `web/src/components/Routing.tsx#Routing`

**Tests** `src/routing/mod.rs#auto_fallback_stale_figures_and_exhaustion_cannot_widen_permissions` `src/routing/mod.rs#a_mismatched_digest_or_an_ambiguous_claude_identity_never_grants_access` `src/routing/project.rs#remotes_and_worktrees_keep_independent_restrictions` `tests/cli.rs#routing_shim_keeps_active_work_isolated_during_a_global_switch_and_personal_run` `crates/remuda-proxy/tests/host.rs#scoped_attempts_use_host_logins_and_recheck_permission_after_a_refusal` `web/src/routing.test.ts` does not retarget grants through a duplicate or partial name.

**Evidence** Retired register entry of the same name, added in 6b352c7 on 2026-12-13, pointing at brain/features/routing.md. The editor arrived in d99917d and the rename guard in 6d9a166 on 2026-12-13.

**Revisit** If API clients gain a trustworthy way to state their project.

**Alternatives** Granting by login name breaks when names are reused. A union of directory and remote matches lets a fork widen access. Falling back when the eligible set runs out would bypass the grant.

**Consequences** A restricted project can stop when its grants are exhausted, and an isolated session lasts only as long as its access token.
