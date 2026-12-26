# DEC-20261218-db8324 Token requests go through one helper that names a rejected refresh token

**Kind** Rule

**Status** superseded

**Who** The maintainer committed it on branch feature/v0.1.0 (79de216). The commits do not say who first proposed it.

**When** 2026-09-28

**What** Every OAuth token request uses one HTTP client, with a 30 s timeout and a remuda user agent, and one response handler. An invalid_grant, refresh_token_reused or refresh_token_expired answer says to sign the credential in again. Any other error quotes at most the first 200 characters of the body.

**Why** The client and token request lived in three copies that had drifted, and only Claude's told the user to sign in again when a refresh token was refused. A token endpoint never echoes a secret back in an error, so a short excerpt is safe to show.

**Where** `crates/remuda-core/src/oauth.rs#client` `crates/remuda-core/src/oauth.rs#token_request` `crates/remuda-core/src/oauth.rs#excerpt` `crates/remuda-core/src/oauth.rs#claims`

**Tests** `crates/remuda-core/src/claude.rs#a_failing_token_endpoint_says_what_it_answered` covers the error excerpt. No test is dedicated to the refused-refresh message.

**Evidence** Commit 79de216 on 2026-09-28 ('one OAuth request helper for both providers') gives the drift as the reason.

**Revisit** If a provider starts returning secrets or long bodies in its errors.
