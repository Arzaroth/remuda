# DEC-20261218-600b6c A switch reaches every session, so artifacts get a hook

**Kind** ADR

**Status** superseded

**Who** The maintainer committed it on branch feature/artifact-hook with a Claude co-author (99f97a6, cf6e4f2). The commits do not say who first proposed it.

**When** 2026-11-10

**What** `remuda hook artifact`, a Claude Code hook, switches to the publishing login for the length of each artifact call and back. The skill printed by `remuda help skill` explains it.

**Why** An artifact belongs to the claude.ai account that published it, and the Artifact tools sign in with whatever Claude Code's credential file holds at the call (tried: a list right after a switch shows the other account's artifacts). Pinning each session with `remuda run` must be chosen at start. A proxy cannot help because artifact calls go to claude.ai with the OAuth token, never through `ANTHROPIC_BASE_URL`. A skill alone is loaded at the model's discretion, so it cannot promise anything, while a hook runs on every artifact call.

**Where** `src/artifacts.rs#hook` `src/artifacts.rs#before` `src/artifacts.rs#after` `src/artifacts.rs#restore_stale` `src/main.rs#hook`

**Tests** `src/artifacts.rs#a_call_on_an_artifact_another_login_published_switches_to_it_and_back` `src/artifacts.rs#a_link_learnt_from_a_list_is_switched_for_and_a_failed_call_still_switches_back` `src/artifacts.rs#a_shared_list_and_an_unknown_artifact_leave_the_login_alone` `tests/cli.rs#the_artifact_hook_switches_to_the_publishing_login_and_back`

**Evidence** Retired register entry of the same name, added in cf6e4f2 on 2026-11-10, pointing at brain/features/artifact-hook.md.

**Revisit** If the Artifact tools accept an account other than the credential file's.

**Alternatives** Pinning each session with `remuda run`. A proxy, which artifact calls bypass. A skill alone.

**Consequences** Every open session runs on the publishing login for the call's length. The switches are ordinary ones, so auto mode's dwell keeps it from moving the CLI under the call.
