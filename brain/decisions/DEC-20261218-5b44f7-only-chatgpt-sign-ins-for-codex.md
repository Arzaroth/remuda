# DEC-20261218-5b44f7 Only ChatGPT sign-ins for Codex

**Kind** Rule

**Status** active

**Who** The maintainer committed it in 7db12c0 and refined it in 81b9085. The commits do not say who first proposed it.

**When** 2026-09-28

**What** `Codex::live` treats an `auth.json` without OAuth tokens as signed out, and an API key or personal access token login is reported as foreign rather than replaced unasked.

**Why** An API key or personal access token has no account to switch between.

**Where** `crates/remuda-core/src/codex.rs#live` `crates/remuda-core/src/codex.rs#foreign_login`

**Tests** `src/commands/codex_tests.rs#an_unstored_codex_login_is_listed_with_its_own_import_hint` covers how an unstored Codex login is listed. No test is dedicated to the API-key case for Codex; `crates/remuda-core/src/grok.rs#an_api_key_is_not_a_login_to_switch` proves the same rule for Grok.

**Evidence** Retired register entry of the same name (7db12c0, 2026-09-28). Commit 81b9085 'an API key or PAT login is not replaced unasked' the same day.

**Revisit** If Codex gains account switching for API keys.
