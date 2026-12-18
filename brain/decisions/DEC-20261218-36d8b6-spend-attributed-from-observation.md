# DEC-20261218-36d8b6 Spend is attributed from what remuda saw, never inferred

**Kind** ADR

**Status** active

**Who** The maintainer committed it on branch feature/attribution-ledger (d2b1f79). The ledger format lives in Inferfolio, the maintainer's shared crate. The commits do not say who first proposed it.

**When** 2026-11-01

**What** remuda writes down, as it happens, which login each CLI's files hold and which Claude session a `remuda run` spent, and TokenGauge reads that ledger (`inferfolio::usage::ledger`). Spend from before the ledger is unattributed. A `remuda run` learns its session from `sessions/<pid>.json`.

**Why** TokenGauge prices transcripts that name no login, and remuda is the one that installs logins. Reconstructing from the switch log misses `remuda run` sessions running beside the live login and logins changed outside remuda. A format in Inferfolio keeps the writer and the reader from drifting. Claude Code already writes `sessions/<pid>.json` for the process remuda started.

**Where** `crates/remuda-core/src/attribution.rs#switched` `crates/remuda-core/src/attribution.rs#noticed` `crates/remuda-core/src/attribution.rs#watch` `crates/remuda-core/src/claude.rs#session_of`

**Tests** `crates/remuda-core/src/attribution.rs#the_live_login_is_written_down_once_and_a_switch_moves_it` `crates/remuda-core/src/attribution.rs#a_login_changed_outside_remuda_is_dated_by_its_file` `crates/remuda-core/src/attribution.rs#a_run_writes_down_its_session_and_the_next_one_after_a_clear` `crates/remuda-core/src/attribution.rs#a_session_file_left_by_another_process_with_this_pid_is_not_this_run_s`

**Evidence** Retired register entry of the same name, added in d2b1f79 on 2026-11-01.

**Revisit** If Claude Code transcripts start naming the account they spent.

**Alternatives** Reconstructing from the switch log after the fact. A Claude Code hook would give each session's id but means writing into Claude Code's settings.

**Consequences** Spend from before the ledger stays unattributed.
