# DEC-20261218-103ada The log is a file of its own, and a repeated failure is one line

**Kind** ADR

**Status** active

**Who** The maintainer committed it on branch feature/event-log (0a8c1a7, 866f043). The commits do not say who first proposed it.

**When** 2026-10-22

**What** What remuda did goes to `<store>/.log.jsonl`, a dot-file at the store root with its own lock. A failure that repeats is written once, until something about that login goes right.

**Why** The sidecars are TokenGauge's contract and the records keep only the latest of each thing. A dot-file is never taken by TokenGauge for a credential. Most lines are written under the store's lock, and a second `flock` on that file from the same process would wait on itself. The refresh timer runs every half hour, and a revoked spare would otherwise fill the log with one line per run.

**Where** `crates/remuda-core/src/logbook.rs#note_once` `crates/remuda-core/src/logbook.rs#append` `crates/remuda-core/src/logbook.rs#lock` `src/commands.rs#log` `web/src/log.ts` `web/src/components/Log.tsx`

**Tests** `crates/remuda-core/src/logbook.rs#a_repeated_failure_is_logged_once_until_something_else_happens` `crates/remuda-core/src/logbook.rs#the_log_is_private_and_never_creates_the_store` `crates/remuda-core/src/logbook.rs#a_full_log_rotates_and_both_halves_are_read` `web/src/log.test.ts`

**Evidence** Retired register entry of the same name, added in 866f043 on 2026-10-22, pointing at brain/features/log.md.

**Revisit** If TokenGauge needs to read remuda's events.

**Alternatives** Writing events into the sidecars or `.last-switch.json` would change TokenGauge's contract and keep only the latest event.

**Consequences** The log has its own lock and rotation, separate from the store's.
