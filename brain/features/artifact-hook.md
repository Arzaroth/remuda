# Claude HTML pages and the native hook

[Decision DEC-20261227-11b3c0](../decisions/DEC-20261227-11b3c0-artifact-api.md)
retires the global switch. Neither command installs a login, including when
`REMUDA_ARTIFACT_SWITCH=1` is still in the environment.

## Direct operations

`src/artifacts/page.rs` selects an explicit Claude login, a unique recorded
owner, the enclosing run or the live login, in that order. A known owner
with zero or several matching logins needs an explicit choice. A legacy bare
account may match several organizations. Selection syncs live credentials
under the store lock and checks routing. When the selected account matches
the enclosing run, the command reads the session's current credentials.
Another account keeps its own stored credentials. The command leaves token
rotation and copy-back to the session. It checks expiry on the selected copy
and confirms the account and organization against the profile before contacting Frame. The local `check` skips this request.

`src/artifacts/page/api.rs` lists pages and resolves the exact Claude link
or UUID through the selected account's accessible pages. Only plain pages
can be edited. A shared writer may patch a page. An external reader cannot
download the HTML. Source requests use the UUID-specific host and a separate
asset token. Redirects are disabled. HTTP errors omit response bodies and request URLs.
The Frame endpoints are private and may change.

An update uses the current version, optionally compares the saved HTML
and patches only index.html. An omitted title or description is preserved.
The description comes from the versioned state when available. Otherwise
the client reads the listing again after capturing the base version. An edit
after that version was read causes a version conflict on publish.
After a publish the command checks identity, version and downloaded bytes.
An update also checks the previous audience, visibility and role. A failed
verification can follow a successful write. A create that returns a valid
UUID includes a recovery link in any subsequent verification error. Read it
with the selected account before retrying. Unverified creates teach no owner.
Only an explicit create starts a page. Delete requires the owner and terminal
confirmation of the resolved ID.

## Shared owner records

`src/artifacts.rs` keeps owner account IDs by slug and UUID in
`<store>/.artifacts.json`. Direct operations merge owner records under the
store lock after the requests finish. Owned reads, verified owned publishes
and mine listings teach ownership. A shared editor never becomes the owner
by editing. Native publishes also remember file paths by session. Inactive
sessions expire after 30 days. A session with a pending legacy restore is
retained and triggers a warning. When PostToolUse or PostToolUseFailure
arrives for that session, the hook attempts to move the pending record to
`completedRestore` without changing the login. A failed write warns on
stderr and leaves `restore` pending. Repair store access and retry the
completion event with the current hook. Before rollback, verify the archive
in `.artifacts.json` and check for other pending restores. An older hook
ignores `completedRestore` but can replay a pending `restore` even with the
old opt-in unset.

A failed owner save preserves completed
results. Listings and page metadata report `owner_recorded: false` and
downloads print the saved path with a warning on stderr. Recover with an
owned read or mine listing.

Claude Code runs `remuda hook artifact` for Artifact, ArtifactComments and
ArtifactData. PostToolUse learns from successful native publishes and mine
listings. PreToolUse advises on known cross-account links and denies a
file-only republish that could create a duplicate. This includes a known file
previously edited through an explicit link whose owner is still unknown.
An explicit link may be shared. A permission hook cannot return a replacement tool result. It points
the session to the command and performs no page write itself. Other events
are ignored except for legacy failure cleanup. `remuda doctor` checks all
three events shown by `remuda help skill` in `src/skill.md`. Keep
PostToolUseFailure so failed calls can finish cleanup across upgrades.
Before a downgrade, restart every opted-in Claude Code session with
`REMUDA_ARTIFACT_SWITCH` unset. Edit by URL afterward. Older hooks allow
file-only publishes for a known path with no owner.

## Retrying a failed archive

Run cleanup **before** downgrading. Wait for the original call to finish,
check the active login and restore write access to the same
[store](../../README.md#the-store). In `.artifacts.json`, find the key under
`sessions` whose `restore` belongs to the finished call. A new Claude session
has a different ID.

For this example, verify the signature on the official v0.58.0
`SHA256SUMS` with the [release key](../architecture/distribution.md#signing).
Check your platform archive against its digest in that signed file before
extracting it into a fresh private directory. Use the absolute path to the
extracted `remuda` throughout cleanup. Stop if either check fails. Some
development builds support `artifact --help` but can still switch logins.

Even if the original session has exited, you can send just its cleanup
event. This Bash example uses `jq` to quote the original session ID.
`PostToolUseFailure` runs the archive step for either outcome without
repeating the publish or recording an owner.

```bash
read -r -p 'Absolute path to verified remuda: ' cleanup_bin &&
  [[ "$cleanup_bin" == /* && -x "$cleanup_bin" ]] &&
  [[ "$("$cleanup_bin" --version)" == 'remuda 0.58.0' ]] &&
  read -r -p 'Original session ID: ' session_id &&
  [[ -n "$session_id" ]] &&
  jq -cn --arg id "$session_id" \
    '{hook_event_name:"PostToolUseFailure",tool_name:"Artifact",session_id:$id}' |
  "$cleanup_bin" hook artifact
```

If the session ID prompt never appears, check the executable path and version.
The hook can exit successfully even if the write failed. Check that
`sessions[ID].completedRestore` contains the previous record and
`sessions[ID].restore` is gone. Resolve any other pending restores before
rolling back.

## Checks

`src/artifacts/page/tests.rs` uses synthetic accounts and a mock Frame
service for versioned publishes, permissions, source isolation and conflicts.
`src/artifacts.rs` tests ledger behavior, including a failed archive and
retry for both completion events. `tests/cli.rs` exercises both
commands together and checks that even the retired opt-in leaves the login alone.

## Sources

- [src/artifacts.rs](../../src/artifacts.rs)
- [src/artifacts/page.rs](../../src/artifacts/page.rs)
- [src/artifacts/page/api.rs](../../src/artifacts/page/api.rs)
- [src/artifacts/page/tests.rs](../../src/artifacts/page/tests.rs)
- [tests/cli.rs](../../tests/cli.rs)
- [src/main.rs](../../src/main.rs)
- [src/skill.md](../../src/skill.md)
- [src/doctor.rs](../../src/doctor.rs)
