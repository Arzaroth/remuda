# DEC-20261218-5fab69 A pin is read only once allowed

**Kind** ADR

**Status** active

**Who** The maintainer committed it on branch feature/run-and-pins (c97c0ed, ef465a2). The approach follows direnv's handling of `.envrc`.

**When** 2026-10-22

**What** A `.remuda.toml` is read only once allowed as it is, recorded as a digest per path in `<store>/.pins.json`. `remuda pin` allows what it writes, and a link or another user's file is never read. A file that cannot be used is passed over with a warning. An unpinned run `exec`s the CLI before touching the store.

**Why** A `.remuda.toml` chooses which of the user's logins spends in a directory, and a clone can carry one, owned by the user like anything they cloned. The shell functions route every `claude` through remuda, so a failure must not block the CLI, and routing must cost nothing where nothing is pinned.

**Where** `src/pins.rs#read_pin` `src/pins.rs#allowed` `src/pins.rs#allow` `src/pins.rs#untrusted` `src/pins.rs#shell_init`

**Tests** `src/pins.rs#the_nearest_allowed_file_that_names_the_cli_pins_it` `src/pins.rs#shell_functions_go_through_remuda_run` `tests/cli.rs#a_pinned_directory_starts_its_cli_on_the_pinned_login`

**Evidence** Retired register entry of the same name, which replaced 'A pin is read only from a file the user owns' (56efacb) in ef465a2 on 2026-10-22.

**Revisit** If pins move into the store instead of the project tree.

**Alternatives** Trusting any file the user owns, the earlier rule, still trusts a pin carried by a clone.

**Consequences** Every edit to a pin file needs `remuda pin` or an explicit allow before it takes effect.
