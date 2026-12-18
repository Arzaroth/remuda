# DEC-20261218-c834de Browser sign-ins carry PKCE and a fresh random state

**Kind** Rule

**Status** active

**Who** The maintainer committed PKCE with the first Claude sign-in (cb5a02e) and moved the helpers into their own module in 4aefc8a. The commits do not say who first proposed it.

**When** 2026-09-25

**What** Each browser sign-in draws a 32-byte random verifier and state, sends the S256 challenge, and exchanges the code with the verifier. A callback or pasted code whose state does not match is not this attempt's. Cursor's sign-in adds a random version 4 uuid.

**Why** remuda signs in as the CLIs' own OAuth clients, whose authorize endpoints take a PKCE challenge as Claude Code, codex-cli and Cursor send it. The state ties a callback or a pasted code to the attempt that asked for it.

**Where** `crates/remuda-core/src/pkce.rs#random` `crates/remuda-core/src/pkce.rs#challenge` `crates/remuda-core/src/pkce.rs#uuid` `crates/remuda-core/src/claude.rs#start_login`

**Tests** `crates/remuda-core/src/claude.rs#the_authorize_url_carries_pkce` `crates/remuda-core/src/pkce.rs#a_uuid_is_version_4` `crates/remuda-core/src/codex.rs#a_device_sign_in_exchanges_the_approval_with_the_verifier_it_carries` uses a mock that recomputes the challenge.

**Evidence** brain/architecture/providers.md and brain/features/sign-in.md describe PKCE per provider. brain/architecture/testing.md says the mocks check PKCE the way the real endpoints do. The repository records the flows as mirrored from the CLIs, not a separate rationale for PKCE.

**Revisit** If a provider moves its CLI to another sign-in flow.
