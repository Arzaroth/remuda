# DEC-20261218-2cb812 A Codex account is a seat, not a workspace

**Kind** Rule

**Status** active

**Who** The maintainer committed the fix in c5b0ab9 and documented it in 136e530. The commits do not say who found the shared workspace id.

**When** 2026-09-28

**What** A Codex login is identified by the access token's `chatgpt_account_user_id`, not by `auth.json`'s `tokens.account_id`.

**Why** `tokens.account_id` is the ChatGPT workspace, which every seat of a Team plan shares, so keying on it made two people one account. The seat id is read out of the token that authenticates, so no file can disagree with it and no network is needed.

**Where** `crates/remuda-core/src/codex.rs#identify` `crates/remuda-core/src/codex.rs#auth_claim`

**Tests** `crates/remuda-core/src/codex.rs#two_seats_of_one_workspace_are_two_accounts`

**Evidence** Retired register entry of the same name (136e530, 2026-09-28). Commit c5b0ab9 'a login is a seat of a workspace, not the workspace' on the same day.

**Revisit** If OpenAI changes the claims its access tokens carry.
