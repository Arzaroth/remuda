# DEC-20261218-261619 A run session links the CLI's directory and copies only the login's files

**Kind** ADR

**Status** active

**Who** The maintainer committed it on branch feature/run-and-pins (56efacb, c97c0ed, ef465a2). The commits do not say who first proposed it.

**When** 2026-10-22

**What** `remuda run` points the CLI at a directory of its own whose entries are symlinks into the CLI's directory, except the files that hold the login, which are copied and merged back key by key when the session ends, the login's keys excepted. The CLI's own copy wins where both changed, except for a token, where the later expiry wins. The session is marked by a shared `flock` every remuda in it holds and by the pid and start time of each CLI it started. Two terminals on one login share one session. The directory and the hold on the login stay until its tokens are safely back in the store. A session exports what the variable it moved held outside as `REMUDA_OUTER_<VAR>`, and remuda reads that first.

**Why** Every other session keeps its login while history, projects and settings stay shared. Claude Code's `.claude.json` carries `oauthAccount` as well as projects and MCP servers, and a link would let the session write another account into the file every other session reads. The kernel drops a `flock` however remuda dies, and the pid record keeps a CLI whose remuda was killed in its session. A second directory would put the login's refresh token in two places. A token nobody can identify yet must wait for the next command rather than be set aside. Without the outer variable a remuda run inside the session would take the session's copy for the CLI's own files and switch or refresh the wrong login.

**Where** `crates/remuda-core/src/session.rs#start` `crates/remuda-core/src/session.rs#prepare` `crates/remuda-core/src/session.rs#merge_back` `crates/remuda-core/src/session.rs#recover` `crates/remuda-core/src/paths.rs#outer` `crates/remuda-core/src/provider.rs#Provider.run_sessions` `src/main.rs#run`

**Tests** `crates/remuda-core/src/session.rs#a_session_links_the_cli_s_files_and_keeps_only_the_login_its_own` `crates/remuda-core/src/session.rs#what_the_session_changed_in_the_copied_files_is_merged_back_but_the_login` `crates/remuda-core/src/session.rs#a_cli_that_outlives_its_remuda_keeps_the_session_and_a_lockless_one_is_finished` `crates/remuda-core/src/session.rs#a_child_forked_meanwhile_does_not_keep_the_session_held` `tests/cli.rs#run_starts_the_cli_on_a_login_of_its_own_and_keeps_what_it_rotated`

**Evidence** Retired register entry of the same name, added in 56efacb and extended in ef465a2 on 2026-10-22, pointing at brain/features/run.md.

**Revisit** If a CLI gains a supported way to run one session on another account.

**Alternatives** Switching globally changes every other session. Linking the login's files lets the session write another account into shared files. Handing the CLI the lock itself lets every child it starts, such as an MCP server or a background job, hold the session open for good.

**Consequences** A session's directory outlives its processes until its tokens are back in the store, and nested remuda commands must honour `REMUDA_OUTER_` variables.
