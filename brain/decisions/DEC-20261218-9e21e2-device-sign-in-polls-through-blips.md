# DEC-20261218-9e21e2 A device sign-in polls through network blips and busy answers

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branches feature/more-providers (0e17eef, 3ef481f) and feature/codex-device with a Claude co-author (9b1c011). The commits do not say who chose the retry counts.

**When** 2026-10-09

**What** A device code sign-in (RFC 8628) polls the token endpoint at the interval it was given, adding 5 s on slow_down, ends on access_denied or expired_token, asks again after up to two unreachable or busy (429 or 5xx) answers in a row and gives up on the third, waits at most 15 minutes, and can be cancelled between steps. Nothing listens locally.

**Why** The user may already have approved the code, and one network blip ended the sign-in and threw that approval away. Cursor's poll already tolerated three errors in a row. Nothing listening means the browser can be on any machine.

**Where** `crates/remuda-core/src/device.rs#DeviceFlow.poll` `crates/remuda-core/src/device.rs#transient` `crates/remuda-core/src/device.rs#MAX_WAIT` `crates/remuda-core/src/device.rs#pause`

**Tests** `crates/remuda-core/src/device.rs#a_device_login_polls_until_approved` `crates/remuda-core/src/device.rs#an_unreachable_token_endpoint_ends_the_sign_in_on_the_third_try` `crates/remuda-core/src/device.rs#a_token_endpoint_is_asked_again_after_two_busy_answers_but_not_a_third` `crates/remuda-core/src/device.rs#a_refused_device_login_says_so` `crates/remuda-core/src/device.rs#a_device_login_can_be_cancelled`

**Evidence** Commit 3ef481f on 2026-10-09 explains the retry. Commit 9b1c011 on 2026-11-10 extended it to 429 and 5xx answers. The 15 minute bound dates from 0e17eef.

**Revisit** If a provider documents a different polling contract.
