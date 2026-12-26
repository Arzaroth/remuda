# DEC-20261226-8b809d Warn about sign-in deadlines on the desktop

**Kind** Rule

**Status** active

**Who** The maintainer approved desktop notifications using the refresh timer. Codex chose a private local record of successful deliveries and a three-second helper deadline.

**When** 2026-12-26

**What** After a scheduled refresh, check each usable provider even if the refresh reported errors. Notify once per login at seven, three and one days left, then when sign-in is required. Send only the most urgent warning due. A successful new sign-in starts a fresh sequence. Skip providers with mismatched directories. Retry unsuccessful delivery at the next check.

**Why** A user can miss a page warning, sleep through several timer runs or have no TokenGauge installation. Each alert names the login and shows the command to run. Desktop availability must never determine whether refresh succeeds.

**Where** `src/main.rs#Cmd` `src/notify.rs#local` `src/notify.rs#Notices.deliver` `src/notify.rs#desktop`

**Tests** `src/notify.rs#reminders_follow_the_deadline_and_reset_after_sign_in` `src/notify.rs#a_refusal_needs_no_known_deadline` `tests/cli.rs#scheduled_sign_in_notifications_do_not_need_the_page_or_tokengauge`

**Evidence** Maintainer's sign-in and monitoring plan approved on 2026-12-26.

**Revisit** If users need to choose which logins or warning thresholds to silence.
