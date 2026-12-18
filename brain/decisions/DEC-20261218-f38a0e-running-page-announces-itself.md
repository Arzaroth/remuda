# DEC-20261218-f38a0e A running page announces itself, its token apart

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch feat/serve-open (44665b3, d24506d). The commits do not say who first proposed it.

**When** 2026-10-03

**What** `serve` writes its URL to a 0600 file only `remuda open` reads, and a separate `serve.json` without a secret for any other program that wants to know whether a page is up. Readers check that the recorded pid still has the recorded start time and that the port answers.

**Why** A page that runs all the time is reached through `remuda open`, not a URL copied from a log: the token is per run, and a journal is persistent and readable by more than the page. Nothing cleans the files up, because a killed process cannot, so a reused pid must not pass.

**Where** `src/served.rs#announce` `src/served.rs#running` `src/served.rs#find` `src/main.rs#open` `crates/remuda-core/src/pidstart.rs#start_time`

**Tests** `src/served.rs#the_status_names_the_server_and_only_the_url_file_holds_the_token` `src/served.rs#a_server_that_stopped_is_not_running` `tests/cli.rs#open_finds_the_page_a_running_serve_shows` `crates/remuda-core/src/pidstart.rs#this_process_has_a_start_time_and_a_gone_one_none` proves a gone pid has no start time.

**Evidence** Retired register entry of the same name, added in d24506d on 2026-10-03.

**Revisit** If `serve` moves behind a socket-activated unit that can hand out the URL itself.
