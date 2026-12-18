# DEC-20261218-6aae31 Auto mode runs inside `serve`

**Kind** ADR

**Status** active

**Who** The maintainer committed it on branch feature/auto-mode (2a68e7e, 579a96d). The commits do not say who first proposed it.

**When** 2026-10-21

**What** Auto mode is a thread in the `serve` process. Without `serve` there is no auto mode.

**Why** The page's service already runs all the time and already follows TokenGauge's snapshot. The refresh timer's half hour is too coarse for a 5-hour window.

**Where** `src/serve.rs#App.auto_round` `src/auto.rs#decide`

**Tests** `tests/cli.rs#auto_says_where_it_would_move_a_cli_and_moves_nothing` covers the decision outside the server. No test runs the thread inside a live server.

**Evidence** Retired register entry of the same name, added in 579a96d on 2026-10-21.

**Revisit** If users want auto mode without running the page.

**Alternatives** A third systemd unit, or a run of the refresh timer, whose half hour is too coarse.

**Consequences** No `serve`, no auto mode.
