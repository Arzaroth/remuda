# DEC-20261223-f84d6b Artifact calls keep the login

**Kind** ADR

**Status** superseded

**Who** The maintainer reported Claude sessions stopping while another session used `claude-artifact`, and asked for a fix. The opt-in variable and the denied republish are Claude's defaults.

**When** 2026-12-23

**What** An artifact call leaves Claude Code's login alone. `remuda hook artifact` names the login that published the artifact and denies a publish without a `url` of a file the session published before, when another login owns the artifact. A session started with `REMUDA_ARTIFACT_SWITCH=1` keeps the switch there and back.

**Why** Claude Code 2.1.356 ties a session to its account. A session that sends while another account is signed in stops with "This session belongs to another account, so nothing was sent". A switch for one session's artifact therefore interrupts every other one.

**Where** `src/artifacts.rs#answer` `src/artifacts.rs#republishes` `src/artifacts.rs#SWITCH_VAR` `src/artifacts.rs#before` `src/artifacts.rs#after` `src/artifacts.rs#restore_stale` `src/main.rs#hook` `src/doctor.rs#artifact_hook` `src/skill.md`

**Tests** `src/artifacts.rs#a_session_that_did_not_ask_leaves_the_login_alone` `src/artifacts.rs#a_republish_is_denied_whoever_else_the_owner_may_be` `src/artifacts.rs#an_update_through_a_shared_link_keeps_the_owner` `src/artifacts.rs#a_switch_back_left_behind_waits_for_a_session_that_asked` `src/artifacts.rs#a_session_that_did_not_ask_still_uses_its_own_artifacts` `src/artifacts.rs#a_call_on_an_artifact_another_login_published_switches_to_it_and_back` `tests/cli.rs#the_artifact_hook_moves_the_login_only_for_a_session_that_asked`

**Evidence** On 2026-12-23 remuda's log held 88 Claude switches by `cli` and 8 by `hook`. A loop of `claude-artifact read --account perso` calls made them in pairs about two seconds apart, and another session stopped at that time. The message is in the 2.1.356 binary.

**Revisit** If the Artifact tools accept an account other than the credential file's, or Claude Code stops tying sessions to an account.

**Alternatives** Keeping the switch for every call. Removing it, which leaves no way to manage a Free login's artifacts from the CLI: `remuda run` on one gets HTTP 403 on the organization policy, tried with and without the live home's cached policy files.

**Consequences** A session can no longer update another login's artifact without the user choosing how. A session that opts in can still stop the others while its call runs. If it dies during the call, the login stays moved until another such session, `remuda use` or auto mode moves it back.

**Supersedes** DEC-20261218-600b6c
