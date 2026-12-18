# DEC-20261218-f47a08 Leave process surfaces uncovered and rank the rest by uncovered lines

**Kind** Rule

**Status** active

**Who** The maintainer committed the coverage script in 3b52a0c and documented the deliberate gaps in 7db12c0. The commits do not say who first proposed them.

**When** 2026-09-28

**What** `scripts/coverage.sh` runs cargo-llvm-cov over the unit and end-to-end tests and lists the files with the most uncovered lines. `main.rs`'s process surface (`--update`, stdin in `login`, binding in `serve`, starting the service in `open`) and `browser.rs` starting a browser stay uncovered on purpose; which browser is picked and the arguments it gets are tested through its helpers instead.

**Why** Those paths start real processes, browsers or services, which tests must keep out of, as AGENTS.md requires for live services. The end-to-end tests run the built binary, so their runs count toward coverage too.

**Where** `scripts/coverage.sh` `src/browser.rs#launcher` `src/browser.rs#installed_as` `src/browser.rs#arguments`

**Tests** `src/browser.rs#a_known_default_browser_is_launched_with_its_private_flag` covers the browser choice without starting one. `.repo/coverage` enforces the floor recorded in DEC-0101.

**Evidence** Commit 3b52a0c 'coverage script' on 2026-09-25. brain/architecture/testing.md and GUIDE.md list the uncovered-on-purpose paths, first written in 7db12c0 on 2026-09-28.

**Revisit** If the floor in DEC-0101 cannot be reached without covering these paths.
