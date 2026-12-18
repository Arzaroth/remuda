# DEC-20261218-d518af A confirmation needs a second click on what it named

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch feature/page-parity (4728462). The commits do not say who found the problem.

**When** 2026-09-29

**What** A destructive or overwriting action arms on the first click and runs on a second click within 4 seconds. The confirmation holds only for what it named, so changing the provider or name asks again, and a second click within 400 ms is ignored so a double-click only arms. The prompt says what is lost.

**Why** An armed button once remembered only that it was armed: after one overwrite prompt, changing the name to another taken one sent force for it unasked. A double-click must not confirm an action the user has not read.

**Where** `web/src/confirm.ts#createConfirm`

**Tests** `web/src/confirm.test.ts` confirms on a second click after 400 ms within 4 s, disarms after 4 s, and asks again about something else.

**Evidence** 4728462 'a confirmation holds for what it named, not a double-click' (2026-09-29), carried into web/ by d26ee0e. brain/features/web-page.md states the 4 s and 400 ms limits.

**Revisit** If an action becomes reversible enough to need no confirmation.
