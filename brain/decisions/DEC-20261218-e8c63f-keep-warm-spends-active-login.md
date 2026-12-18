# DEC-20261218-e8c63f Keep-warm spends the active login and waits for TokenGauge between pings

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch feature/keep-warm (f32199c, c41aa97). The commits do not say who chose the 10 minute retry.

**When** 2026-10-21

**What** A ping on the login a CLI is on uses its live credentials and never refreshes them. A login is pinged again only once TokenGauge has asked about that login since the last ping. A failed ping waits 10 minutes. A login's card says what the server's last round did: pinged, failed, open, or waiting and why.

**Why** The CLI holds the active refresh token, as for the proxy. The active login is the one whose window matters most. remuda has no figures of its own, and until TokenGauge asks, a closed window still looks closed, so without the wait every round would ping again. The snapshot's own time is not enough, since TokenGauge carries a login the CLI is not on between asks, and a nudge after each ping would otherwise become a loop.

**Where** `src/warm.rs#due` `src/warm.rs#plan` `crates/remuda-proxy/src/ping.rs#ping` `web/src/warm.ts#warmLine`

**Tests** `src/warm.rs#the_active_login_is_spent_but_never_refreshed` `src/warm.rs#a_login_waits_for_its_own_ask_not_the_snapshot` `src/warm.rs#a_login_is_not_due_without_figures_a_window_or_a_newer_snapshot` `src/proxy/ping_tests.rs` covers what each provider is sent. `web/src/warm.test.ts` says what the last round did.

**Evidence** Retired register entry of the same name, added in c41aa97 on 2026-10-21. The card line came in 025a543 the same day.

**Revisit** If remuda gains usage figures of its own or TokenGauge reports per-login ask times.
