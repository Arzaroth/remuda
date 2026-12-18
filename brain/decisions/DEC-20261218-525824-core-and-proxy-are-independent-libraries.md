# DEC-20261218-525824 Credential management and the proxy are libraries independent of the CLI

**Kind** ADR

**Status** active

**Who** The maintainer committed the split on branches refactor/core-crate (01f91b0) and refactor/proxy-crate (2408e9e) and states the contract in AGENTS.md. The commits do not say who first proposed it.

**When** 2026-12-13

**What** remuda-core owns login storage and changes to live credentials, and builds without the web page, the command parser or the proxy. remuda-proxy forwards requests through a read-only interface its host provides: the host supplies client authentication, opaque login handles and request logging. Neither library depends on the other, and the CLI, page, scheduling, project permissions and service management stay in the application.

**Why** Another Rust project can then manage logins or embed the proxy without the remuda binary's defaults. Keeping credential changes and machine settings in the application means the proxy never holds more than the handles its host hands it.

**Where** `crates/remuda-core/Cargo.toml` `crates/remuda-core/src/lib.rs` `crates/remuda-proxy/Cargo.toml` `crates/remuda-proxy/src/lib.rs#Backend`

**Tests** `crates/remuda-core/tests/credentials.rs#a_consumer_can_save_and_reopen_a_login_without_the_cli` `crates/remuda-proxy/tests/host.rs#an_independent_host_authenticates_routes_and_records` `.github/workflows/ci.yml` tests each crate on its own with cargo test -p.

**Evidence** Commits 01f91b0 and 2408e9e on 2026-12-13. The proxy commit body: let hosts supply client authentication, opaque login handles and request logging, and keep credential changes and machine settings in the application. brain/architecture/overview.md and the crate READMEs describe the boundary.

**Revisit** If a host needs the proxy to change credentials itself, or the two crates need a shared type.

**Alternatives** Keeping everything in the binary, as before 2026-12-13, which no other host could reuse.

**Consequences** The binary wires the two crates together through its own adapters, and each crate must build and test without the workspace defaults.
