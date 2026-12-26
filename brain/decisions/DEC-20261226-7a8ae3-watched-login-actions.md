# DEC-20261226-7a8ae3 Watched login actions

**Kind** Rule

**Status** active

**Who** Codex chose how to display the maintainer's per-key renewal permission.

**When** 2026-12-26

**What** Include `canRelogin` for each visible login. Offer desktop sign-in for verified accounts on supported providers when this key allows it. Otherwise direct the user to the server. Every successful status check clears reminders for resolved conditions.

**Why** A read-only key can report a problem that it cannot fix. A successful manual check between timer runs must let a new refusal trigger a fresh alert.

**Where** `src/serve.rs#login_status` `src/watch.rs#Login.action` `src/watch.rs#Machine.check` `web/src/components/Health.tsx`

**Tests** `src/watch.rs#watch_uses_the_current_permission_after_a_manual_recovery` `src/serve.rs#watched_sign_in_from_status_renews_only_the_server_and_updates_the_desktop` `src/serve.rs#proxy_login_status_exposes_only_permitted_names_and_deadlines`

**Evidence** Integration of monitoring with opt-in remote sign-in on 2026-12-26. See DEC-20261226-f794af and DEC-20261226-182919.

**Revisit** If a provider offers several ways to renew a login remotely.
