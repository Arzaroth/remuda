# DEC-20261226-15eb25 Monitor sign-ins from a desktop

**Kind** ADR

**Status** active

**Who** The maintainer chose monitoring multiple proxies with their existing keys. Codex chose HTTPS outside numeric loopback, an eight-second timeout and a private file for keys and the last results.

**When** 2026-12-26

**What** Check a machine before adding it. Read a key with echo off, from stdin or from a confirmed client environment pair. Do not follow redirects. Poll from both `remuda watch` and the refresh timer outside the credential lock. Show the last status on the local page. Use the same reminders as local logins, and notify once after a day without a successful check.

**Why** A user whose only logins are on a remote server needs to hear about sign-in deadlines, provider refusals and a broken connection. The desktop needs no provider credential and can check several servers independently.

**Where** `src/watch.rs#run` `src/watch.rs#fetch` `src/watch.rs#Machine.remind` `src/main.rs#Cmd` `src/seal.rs#read_hidden` `src/notify.rs#Stage` `src/serve.rs` `web/src/components/Health.tsx` `web/src/types.ts`

**Tests** `src/watch.rs#watch_only_accepts_https_or_numeric_loopback_and_never_redirects` `src/watch.rs#watch_notifies_once_per_stage_and_once_per_outage` `tests/cli.rs#watch_checks_two_machines_with_private_keys_and_recovers_from_refusal` `src/serve.rs#watched_logins_are_local_and_never_include_keys`

**Evidence** Maintainer's monitoring and sign-in plan on 2026-12-26.

**Revisit** If users need separate notification schedules or private certificate authorities per server.

**Alternatives** Watching over SSH requires unattended agent access. The remote management page needs broader permissions than watching.

**Consequences** The watch file contains proxy credentials and stays local. A revoked key stops new status reports. The local page displays the last check without making network calls.
