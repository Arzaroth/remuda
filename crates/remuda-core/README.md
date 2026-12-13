# remuda-core

Manage multiple logins for a CLI from Rust. The crate provides the credential
store, built-in providers, sign-in, import, refresh, switching and isolated
sessions. It builds without the web page, command parser or inference proxy.

## Use from another Rust project

```toml
[dependencies]
remuda-core = { git = "https://github.com/Arzaroth/remuda", tag = "v0.46.0" }
```

This example lists the verified names in a stored snapshot. It does not open a
live login, refresh a token or print any credentials.

```rust,no_run
use remuda_core::{Store, paths};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open(&paths::store_root());
    for entry in store.list("codex")? {
        if entry.verified {
            println!("{}", entry.qualified());
        }
    }
    Ok(())
}
```

A snapshot can be stale if a CLI rotated its tokens. For a live operation,
hold the store lock across synchronization and any subsequent changes.
`ops::switch` synchronizes the live login itself. The last argument below
protects a login that has not been saved.

```rust,no_run
use remuda_core::{Store, codex::Codex, ops, paths};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = Store::open(&paths::store_root());
    let codex = Codex::from_env()?;
    let _lock = store.lock()?;
    println!("{}", ops::switch(&store, &codex, "work", false)?);
    Ok(())
}
```

For import, pass the state from `ops::sync_live` to `capture::import` under
the same lock. For interactive sign-in, finish `Provider::begin_login` outside
the lock, then call `capture::save_login`. It acquires its own lock and checks
for conflicts. Provider IDs use lowercase ASCII letters. Treat entries as
secrets, including when logging errors or debug output.

Run `cargo test --locked -p remuda-core` from the workspace root. The
`test-support` feature supplies fixtures to Remuda's own tests.

## Managed sessions in the workspace

Call `session::start_managed` under the store lock after the application
has decided which login to allow. Core synchronizes the live login,
checks the selected identity and returns an isolated session even for
the active account. Check `Lease::access_only()` to tell the caller when
the global CLI retains renewal and the session ends at token expiry.
Release the store lock while the process runs. Use `Lease::started` to
register the child and `session::leave` under the lock when it exits.

`Entry::has_verified_identity` checks the stored metadata and digest.
`Entry::confirm_identity` compares the actual credential with that
identity through its provider. To use these APIs with the Git
dependency above, replace the `tag` field with
`rev = "995d508f384a5d0d796978469616089380fa3914"`.
