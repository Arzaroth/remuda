# DEC-20261218-b878d3 A switch records when it happened, so usage from before it is not drawn on the new login

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch feature/page-redesign (9ff02e0). The commits do not say who first reported the wrong usage.

**When** 2026-09-29

**What** Every switch and sign-out writes its time per provider to `<store>/.last-switch.json`, best effort. The page state reports it, and until TokenGauge's unnamed snapshot is newer than the last switch the page says it is waiting for TokenGauge instead of showing that snapshot on the new login.

**Why** TokenGauge's snapshot names no account, so right after a switch it still held the previous login's windows and the page showed them on the new one.

**Where** `crates/remuda-core/src/switches.rs#switched` `crates/remuda-core/src/switches.rs#switches` `crates/remuda-core/src/ops.rs#switch_when` `src/shown.rs#behind`

**Tests** `src/shown.rs#an_unnamed_snapshot_older_than_the_last_switch_is_behind` `src/serve.rs#the_state_reports_the_vitals_and_tokengauge_usage` checks the reported switch time.

**Evidence** Commit 9ff02e0 on 2026-09-29 explains the problem and the record. brain/features/switching.md step 6 describes it.

**Revisit** If TokenGauge's snapshot starts naming the account it describes.
