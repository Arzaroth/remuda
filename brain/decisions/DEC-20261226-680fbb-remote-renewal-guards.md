# DEC-20261226-680fbb Remote renewal guards

**Kind** ADR

**Status** active

**Who** The maintainer approved same-account renewal from a local desktop. Codex chose the registration check, admission limit and partial success response.

**When** 2026-12-26

**What** Require the registration digest shown by local Status before starting authorization. Check the current key, provider, login and scope on the server. Limit remote sign-in to four simultaneous calls. Enforce each read deadline at the TCP layer throughout TLS. A saved login whose active installation failed returns `saved: true` and `installed: false`. Refresh the desktop report and tell the operator to recover on the server.

**Why** Watch names can be reused. Interactive provider waits and fragmented reads must leave capacity for other clients. A failed installation after persistence requires different recovery from a refused save.

**Where** `src/serve.rs#login_status` `src/serve/relogin.rs#remote_login` `src/watch.rs#registration` `src/watch/login.rs#begin` `src/watch/login.rs#finish` `src/proxy/scoped.rs#visible_logins` `crates/remuda-core/src/capture.rs#SavedButNotInstalled` `crates/remuda-proxy/src/tls.rs#Transport` `crates/remuda-proxy/src/listen.rs#Timed` `crates/remuda-proxy/src/http.rs#Connection` `web/src/components/Health.tsx` `web/src/types.ts`

**Tests** `src/serve.rs#watched_sign_in_from_status_renews_only_the_server_and_updates_the_desktop` `src/serve.rs#watched_sign_in_refreshes_status_and_reports_a_failed_active_install` `src/serve.rs#proxy_relogin_requires_the_same_key_and_account` `src/serve/relogin.rs#renewal_capacity_is_separate_from_status_and_survives_revocation` `crates/remuda-proxy/src/tls.rs#tls_transport_rechecks_the_deadline_between_reads` `crates/remuda-core/src/capture.rs#failed_codex_install_keeps_equal_expiry_tokens_through_sync`

**Evidence** PR #148 review and a synthetic two-store test with an obstructed active CLI write on 2026-12-26.

**Revisit** If providers support cancellation or the listener capacity changes.

**Alternatives** Checking the machine only at Finish misses replacement before Begin. Waiting for provider cancellation requires provider-specific changes.

**Consequences** Old Status tabs need a reload. Excess sign-in calls get 503. A revoked request can finish waiting but cannot save with a revoked grant.
