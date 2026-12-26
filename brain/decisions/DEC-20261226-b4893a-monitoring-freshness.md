# DEC-20261226-b4893a Monitoring freshness

**Kind** Rule

**Status** active

**Who** Codex selected these safeguards for the maintainer's desktop reminder and monitoring request.

**When** 2026-12-26

**What** Take the reminder lock before reading a fresh local snapshot, then release the store lock before delivery. Reject incomplete reports with a generic 503 if a credential cannot be read in a provider being reported. Check only the chosen account for remote sign-in. Generate IPv6 machine names with an ipv6- prefix and replace colons with hyphens.

**Why** Concurrent scheduled runs can otherwise erase newer delivery records. Treating a damaged credential as absent can suppress reminders. Unrelated provider damage must not prevent a verified renewal.

**Where** `src/main.rs` `src/notify.rs#deliver_local` `src/watch.rs#default_name` `src/proxy/scoped.rs#visible_logins` `src/serve.rs#login_status` `crates/remuda-core/src/store.rs#list_checked`

**Tests** `src/notify.rs#reminder_lock_spans_snapshot_and_delivery_but_store_lock_does_not` `src/watch.rs#watch_only_accepts_https_or_numeric_loopback_and_never_redirects` `src/watch.rs#watch_uses_the_current_permission_after_a_manual_recovery` `src/serve.rs#proxy_login_status_exposes_only_permitted_names_and_deadlines`

**Evidence** PR #148 review and synthetic checks with a missing metadata file and an unavailable provider directory on 2026-12-26.

**Revisit** If the proxy can provide a partial status report without leaking restricted login names.
