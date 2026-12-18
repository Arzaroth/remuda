# DEC-20261218-211443 The timer checks it sees what the shell sees

**Kind** Rule

**Status** active

**Who** Raised as issue #5 in a review round; the maintainer committed the fix in 83f2a85, moved the record into the store in 5cc6f5f, and replaced the INVOCATION_ID test with an explicit marker in d598f8b. The repository does not record who reported the issue.

**When** 2026-09-28

**What** Every interactive command records the store and each CLI's directory. The installer copies the variables once. A scheduled `refresh` stops when the store differs from the recorded one, skips any CLI whose directory differs, and fails closed when there is no record. The record lives in its store rather than under `$XDG_STATE_HOME`. Units say they are one (`--scheduled`, `REMUDA_SERVICE=1`) rather than remuda guessing from `INVOCATION_ID`, and units from before the marker are known by their cgroup (`remuda-*.service`). `remuda-serve.service` is checked the same way and leaves out each CLI it cannot vouch for.

**Why** A systemd user service does not inherit a shell's environment, and a timer that looks in the default place for a login kept elsewhere refreshes the active credential. `$XDG_STATE_HOME` is a variable the timer does not see either, and a record per store means a one-off run against a scratch store cannot stop the timer for the real one. GNOME runs its terminal as a systemd user service, so every shell it opens carries `INVOCATION_ID` and its commands never recorded anything. Nothing guarantees an update rewrote old units, and one taken for a shell would refresh the shell's active login.

**Where** `src/dirs.rs#record` `src/dirs.rs#plan` `src/dirs.rs#is_service` `src/dirs.rs#in_remuda_unit` `systemd/remuda-refresh.service` `systemd/remuda-serve.service` `src/serve.rs#App.leaving_out`

**Tests** `src/dirs.rs#a_plan_skips_what_moved_and_everything_without_a_record` `src/dirs.rs#a_remuda_unit_is_known_by_its_cgroup` `tests/cli.rs#the_scheduled_refresh_stops_where_the_shell_looked_elsewhere` `tests/cli.rs#a_serve_run_by_systemd_leaves_out_the_clis_whose_directory_moved_and_prints_no_token` `src/units.rs#every_service_says_it_runs_as_one`

**Evidence** Retired register entry of the same name (01286a1, 2026-09-28). Commit 83f2a85 closes issue #5. The retired entry said a `serve` under systemd refuses to start; since 5fbb90b on 2026-11-15 it leaves out only the CLIs whose directory moved, as brain/architecture/web.md describes.

**Revisit** If systemd user units gain a reliable way to inherit the login shell's environment.
