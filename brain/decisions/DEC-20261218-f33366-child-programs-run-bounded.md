# DEC-20261218-f33366 A program remuda runs has a deadline and a capped output

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branches feature/usage-tab (6a8172c) and feature/versions-page (490b5ae, 852c4a5), and the busy-binary retry on fix/macos-followups with a Claude co-author (3de70c0). The commits do not say who chose the limits.

**When** 2026-11-02

**What** remuda runs other programs (TokenGauge, the CLIs, `security`, the firewall tools) through one runner: nothing on stdin unless given, killed at a deadline, output read to its end within that deadline and kept up to a limit, and a program still being written retried for up to a second.

**Why** A process TokenGauge left behind could hold the pipes open after it exited, and the reads waited on it without a limit. A child that wrote more than the limit blocked on the full pipe and was killed at the deadline, so a chatty `tokengauge --update` read as a timeout. A program upgraded in place, or a script written while another thread forked, cannot be run for a moment.

**Where** `crates/remuda-core/src/child.rs#run` `crates/remuda-core/src/child.rs#run_fed` `crates/remuda-core/src/child.rs#drain` `crates/remuda-core/src/child.rs#spawn`

**Tests** `crates/remuda-core/src/child.rs#output_past_the_limit_does_not_hold_the_child`

**Evidence** Commits 6a8172c and 852c4a5 on 2026-11-02 give the pipe reasons. Commit 490b5ae the same day made the runner shared. Commit 3de70c0 on 2026-11-18 added the retry.

**Revisit** If a caller needs to stream a child's output instead of collecting it.
