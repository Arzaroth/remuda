# Testing

`cargo test --locked -p remuda-core` exercises credential handling without
building the page or proxy. The [consumer test](../../crates/remuda-core/tests/credentials.rs)
saves and reads a synthetic login through the public API.

`cargo test --locked -p remuda-proxy` runs the standalone library tests with
the Claude Code adapter disabled. Its [host test](../../crates/remuda-proxy/tests/host.rs)
uses a local mock and checks key rejection, forwarding, logging and port reuse.

`cargo test` covers all three workspace members with Remuda's features enabled.
It runs the unit tests, `tests/cli.rs`, `tests/install.rs`,
`tests/packaging.rs` and `tests/brands.rs`. Nothing reaches the network or touches the developer's
own logins.

- **Providers take their endpoints and paths as values.** `claude::Api::local`
  and `codex::Api::local` point at a mockito server, `Claude::at` and
  `Codex::at` at a temp directory.
- **Only debug builds can be redirected.** `Api::claude()` and `Api::openai()`
  read `REMUDA_TEST_CLAUDE_API` / `REMUDA_TEST_OPENAI_API` under
  `#[cfg(debug_assertions)]`, which is how `tests/cli.rs` puts a mock in front
  of the built binary. A release build has no way to send a token elsewhere.
  `REMUDA_TEST_GH` names the `gh` Copilot asks for the GitHub CLI's token the
  same way; `tests/cli.rs` points it into the throwaway home, where a test
  that wants one writes a stand-in, so the developer's own `gh` login, which
  may live in the system keyring, is never read. `ApiKey::with` drops that
  lookup for unit tests (`falling_back_to` gives one back).
  `REMUDA_TEST_AGY` names Antigravity's `agy` and `REMUDA_TEST_SECRET_TOOL`
  libsecret's `secret-tool`, so no test reaches the desktop's keyring.
  `REMUDA_TEST_SECURITY` names the macOS `security` tool, and turns the
  Keychain on wherever it is set: `tests/cli.rs` gives every run a shell
  stand-in keeping items as files under the throwaway home, so the CLI tests
  take the Keychain path on Linux too and never touch a real Keychain on a
  Mac. Unit tests give `SecureStorage` an in-memory one
  (`securestorage::testing::Fake`). The one test that writes the real login
  Keychain is ignored by default: `cargo test -- --ignored the_real_keychain`
  on a Mac, from its own session or after `security unlock-keychain`.
  `REMUDA_TEST_SYSTEMCTL` names the `systemctl` a service asks for the
  desktop session's display; `tests/cli.rs` sets it to `/bin/false`, and a
  test that wants a session writes a stand-in printing one.
- **Scheduled Codex recovery** uses the [shared v1 fixture](../../tests/fixtures/tokengauge-codex-401.json)
  and fixed timestamps for evidence boundaries. With debug assertions,
  `test-support` and the mock OpenAI endpoint, `REMUDA_TEST_PROC` supplies
  a synthetic process list so a real session cannot affect the tests.
- **Offline is a port nobody listens on** (`ops::testing::OFFLINE`), so
  connecting is refused at once, and one no other test's server can be given.
  On Linux it is bound once and kept for the whole run without listening.
  macOS drops a connection to such a port and each request would wait out its
  30 second limit, so there it is port 1, which the system never hands out. It
  serves the paths that must behave when a confirmation fails.
- **`ops::testing`** holds the shared fixtures: an `Env` with a temp store and a
  `Claude` pointed at it, `oauth(...)`, `account(...)`, `stored(...)`,
  `sign_in(...)`, and a profile body.
- **Codex sign-in** is completed for real: the test binds the callback listener
  on an ephemeral port, drives it with a raw TCP request, and the exchange hits
  the mock. JWTs are fabricated unsigned.
- **`tests/cli.rs`** runs the built binary with `env_clear()`, a temp `HOME`
  and both providers pointed at a mockito server that knows the profile behind
  each token `sign_in` writes and errors on anything else. `LLVM_PROFILE_FILE`
  passes through so coverage counts the binary.
- **PKCE is checked the way the real endpoints check it**: the mocks recompute
  the challenge from the verifier the exchange sent and compare it with the one
  in the authorize URL, and match the redirect URI.
- The whole suite passes with no network and an empty `HOME`, which is the
  check that nothing reaches the network or a real login:
  `CARGO_HOME=~/.cargo RUSTUP_HOME=~/.rustup HOME=$(mktemp -d) unshare -rn sh -c
  'ip link set lo up && cargo test --locked --offline'`, with rustup's `cargo`
  first on `PATH` (a shim that reads `HOME`, such as mise's, fails there).
  Cargo keeps its registry and toolchain under the real homes and must not
  fetch; loopback must be up because the mock servers listen on 127.0.0.1.
- **`serve`** is tested through `App::handle` with synthetic requests; `http.rs`
  over real sockets, with short limits: refusal before a body, oversized,
  stalled and malformed requests, the connection limit, and the event
  stream: a change to the store or the snapshot, the keepalive, and its slot
  limit. `tests/cli.rs`
  starts the real `serve` on port 0 to check that `open` reaches it, and runs
  it with `REMUDA_SERVICE` set to check the systemd behaviour. `sync-units` is
  run with a fake `systemctl` first on `PATH` (on macOS a fake `launchctl`
  named by `REMUDA_TEST_LAUNCHCTL`, debug builds only) that logs its arguments, so no
  test reaches the real user manager.
- **`tests/install.rs`** pipes `scripts/install.sh` into `bash -s` the way
  `curl | bash` does, against a release laid out in a temp directory
  (`REMUDA_DOWNLOAD_BASE`, read over `file://`), with `env_clear()`, a temp
  `HOME` and a `systemctl` stub that fails, so the installer's restart of a
  running `remuda-serve.service` cannot reach the real one. It checks that a
  matching archive installs and that a wrong digest, a missing `SHA256SUMS` or
  an archive the sums do not list installs nothing.
- **`tests/packaging.rs`** reads the packaging files as text: every unit in
  `systemd/` is in `nfpm.yaml` and `check-package.sh`, runs the binary by the
  prefix the packages rewrite, and every completion script reaches each
  package.
- **`tests/brands.rs`** checks `web/src/icons.ts` is `inferfolio::brands`
  written out, and rewrites it under `REMUDA_BLESS=1`.

The page's own logic is tested with Vitest under `web/` (`pnpm test`): which
figures each login shows, how the summary adds logins up (weighted and
absolute), when a snapshot is behind a switch, what each
confirmation names, and the two-click timing. Only the helpers are tested;
the components are checked by hand against a scratch store.

`scripts/coverage.sh` (cargo-llvm-cov) prints the summary and the files with the
most uncovered lines. Uncovered on purpose: `main.rs`'s process surface
(`--update`, stdin in `login`, binding in `serve`, starting the service in
`open`) and `browser.rs` starting a
browser; which browser it picks and the arguments it passes for each window
are tested through `launcher`, `installed_as` and `arguments`.

## Branch checks

Run `mise run check` during development. Run `mise run gate` on committed
changes in a clean checkout with full history. If `origin/HEAD` is missing or points to the wrong target,
set `BASE_REF` to the remote-tracking ref for the PR target branch. For a PR
that targets `master` on `origin`, run
`BASE_REF=origin/master mise run gate`. First install the locked dependencies in `web/`. The gate builds the page, runs its tests and tests each library independently. Linux CI enforces at least 94% Rust line coverage across the workspace. Raise the floor toward 98% as coverage improves.
The [CI workflow](../../.github/workflows/ci.yml) reuses compiled third-party crates in
its Rust jobs. Each job and platform has its own entry, keyed on the lockfile, the compiler
and the build settings. Only runs on `master` store one, and Remuda's own crates are left
out, so they are always compiled from the checkout. Without an entry a job compiles
everything. CI also builds without incremental state and with line tables only, which
a backtrace still turns into files and lines.

The gate fails if the branch has no commits beyond the comparison base.
It also fails if the branch exceeds a file limit in
[reviewers.json](../../.repo/reviewers.json). See
[DEC-20261222-c34426](../decisions/DEC-20261222-c34426-reviewer-file-limits.md).
On a fork, fetch the upstream target and set `BASE_REF` to that ref.
For a full scan without a branch diff, use `mise run audit`.

PRs check mapped contracts and compare security findings with the merge base.
`mise run audit` checks the full history for secrets and the current tree for
security issues. It also lists source changes since each mapped page was edited.
Review those candidates against the tests before changing the documentation.

## PR comparison

The read-only evidence job runs on relevant changes, including drafts.
The workload is **Dashboard startup through first overview render including Chromium and Playwright**.
The visual fixture is **Overview with synthetic provider state**. The report compares equal viewports and highlights changed pixels.
Rust-only changes use the offline test named in the scenario instead.
The driver compares the unique merge base with the PR head. The artifact keeps
the original base and head IDs and records the merge base as `measured_base`.
Each timed sample has 60 seconds before the driver stops its process group.
CI selects Node 22.23.3 from the project tool configuration.

Both revisions run with the same driver. After warm-up, eleven alternating
runs per revision give median and p95 elapsed time and peak resident memory.
Use the CI summary and the bot's `ci-comparison` artifact for investigation.
These measurements neither approve changes nor trigger OCR.

## Sources

- [Workflow](../../.github/workflows/evidence.yml), [paired measurements](../../.repo/evidence.py) and [workload](../../.repo/scenario.py)

[Gate](../../mise-tasks/gate), [project tests](../../.repo/test),
[coverage](../../.repo/coverage), [security workflow](../../.github/workflows/baseline.yml),
[documentation checks](../../.repo/brain.py)

- [crates/remuda-core/src/ops.rs](../../crates/remuda-core/src/ops.rs) (`testing` module)
- [tests/cli.rs](../../tests/cli.rs)
- [Process guard](../../crates/remuda-core/src/process.rs)
- [Recovery tests](../../src/recovery.rs)
- [scripts/coverage.sh](../../scripts/coverage.sh)
- [web/src/](../../web/src/) (`*.test.ts`)
