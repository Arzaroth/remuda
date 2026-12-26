# Setting up another machine

`remuda export [FILE] [--move NAME]... [--without-s3-keys] [--passphrase-file F]`
on this machine and `remuda restore [FILE] [--force] [--passphrase-file F]
[--no-sign-in] [--paste | --no-paste]` on the new one give it the same logins and settings, and enrol
it in TokenGauge's fleet, without a browser on the new machine or a password
sent to it. Keeping machines in step afterwards is not this: that is hub and
satellites, still on the roadmap.

## The bundle

`export::build` reads the live logins back first (`ops::sync_live`), then
sorts every stored login:

- **Carried as they are**: those whose `Provider::portable` holds, meaning their
  tokens work from two machines at once. That is the API keys (nothing to
  refresh) and Cursor (its refresh answers with an access token, and has not
  been seen to return a new refresh token; one that does is kept), and
  Antigravity (Google keeps the refresh token). The
  credential file goes across byte for byte (`Store::files`,
  `Store::put_files`), so `credsDigest` matches there exactly when it matched
  here: a login `ops::heal` could not identify yet goes across unverified and
  stays so until it is healed there. The sidecar goes across as JSON and is
  written again, keeping `accountId`, and one without `credsDigest` is given
  one on the way in.
- **Listed, to sign in again**: Claude Code, Codex, Grok and Kimi, whose
  refresh is single use. Two machines holding one refresh token race, and the
  first refresh signs the other out; Grok's server treats a second use after
  about a minute as theft and revokes both. The list holds the provider, name,
  account id, email and label, and no token.
- **`--move NAME`** carries a login's tokens instead, for a machine being
  retired. The login a CLI uses, or one in a `remuda run` session, is refused
  before anything is sent. The bundle is read under the store lock; once it
  has gone, `export::drop_moved` takes the lock again, sets the login's tokens
  aside (`Store::set_aside`, path printed) and removes it, unless its
  credential file is no longer the one sent: a running `serve` may have
  refreshed it while the other side was typing the code, leaving the bundle
  with a spent refresh token, so the login stays here with a warning.

The bundle also includes `config.toml` as text and the proxy's `.proxy.json` with its
client keys, certificate paths and public URL removed. A proxy with a configured
certificate travels with LAN access off to prevent exposing an HTTP listener.

The bundle includes the TokenGauge fleet from `tokengauge --sync-export`.
This covers the fleet key, the `[sync]` transport and the S3 keys. The
device id and label stay local. `--without-s3-keys` drops the S3 keys. Without TokenGauge, or without a
fleet key, export says so and goes on.

Never carried: the log, the attribution ledger, the proxy's request log,
`.dirs.json`, `.pins.json`, `.runs/`, the `.last-*` records, `.received-*`
and `.set-aside-*` files.

## How it travels

- **wyrmyon (`wyrm`), then magic-wormhole (`wormhole`)**, whichever is on
  `PATH` (`export::Via`). export writes the bundle into a private directory
  (`export::Private`, 0700, removed afterwards) and runs `send --hide-progress
  <file>` with the terminal attached, so the tool prints the code and waits.
  restore runs `receive --accept-file --hide-progress -o <file>` the same way,
  so the tool asks for the code itself and it never reaches a command line or
  remuda. The wormhole seals the transfer end to end under the code.
- **A file**, when FILE is given: sealed in age's scrypt format
  ([seal.rs](../../src/seal.rs), the `age` crate), so `age -d` opens it too. The
  passphrase is typed twice at `/dev/tty` with echo off, or read from the first
  line of `--passphrase-file`. The terminal's settings come back when the
  prompt ends, and when a signal (Ctrl-C) ends remuda there. The file is
  created 0600 and never written over. Without FILE and without a wormhole
  client, export refuses and says to give one.

## Restoring

`export::restore` writes what this machine lacks and keeps what it has unless
`--force`:

- Carried logins are stored, except one whose name is taken (kept) or whose
  account is stored here under another name (skipped). Either way, when the
  provider renews tokens and the file here is not the same, the tokens carried
  are set aside and the path printed: for a moved login they are the only
  copy. A login of a provider this remuda does not know is skipped and
  nothing of it is kept here. It stays on the sending machine: a copied one
  in the store there, a moved one in the set-aside file export printed, or in
  the store there when a refresh changed its tokens after the bundle read
  them (`export::drop_moved`).
- With `--force`, a login stored here is replaced only as a switch or a remove
  would allow it: the live login is read back first (`ops::sync_live`), and
  the one the CLI uses, one in a `remuda run` session, or any when which one
  the CLI uses is unknown, is kept, the tokens carried set aside. What a
  replaced login held is set aside, an API key as well as tokens: the key
  here may be its only copy.
- A login stored here that cannot be read (its sidecar missing, not JSON or
  incomplete, or its credential file not JSON) is kept as it is, even with
  `--force`, the tokens carried set aside, and the rest goes on; a listed
  login under such a name is skipped instead of offered.
- A carried login is kept as it is here when what it holds cannot be set
  aside, and reported when it cannot be written; when the logins stored here
  cannot be listed, a carried login is skipped and a listed one is not
  offered. Each time the tokens carried are set aside and the rest goes on.
- Tokens carried that can be neither stored nor set aside (the provider's
  directory here cannot be written) are reported and the rest goes on, the
  sign-ins included; restore then fails, naming those logins.
- `config.toml` is checked (`Config::check`) against the logins stored here plus
  those listed to sign in, since names do not change, and written only when it
  passes; problems, the logins here not being listed, or a config that cannot
  be read or written are printed and the config here stays. A listed login
  whose sign-in is put off or fails stays named there, and the page still saves
  the config, as long as an edit names no other unknown login.
- The proxy's settings are written when there are none; `--force` replaces
  them but keeps the destination's client keys, certificate paths and public URL.
  Unreadable local settings or malformed incoming settings leave local
  settings alone, even with `--force`. The rest of the restore continues.
- The fleet goes to `tokengauge --sync-join -` on stdin (`--sync-force` with
  `--force`), then `tokengauge --sync-test` runs. A TokenGauge that cannot run,
  fails, or exits before reading the fleet, is reported and the rest stays
  restored, the sign-ins included.
  TokenGauge refuses a machine already in another fleet unless forced, and
  writes its own files: remuda never touches them.

A bundle received over a wormhole is written to the store as
`.received-<ms>.json`, 0600 (`export::keep_received`), in two cases only,
since it may then hold the only copy of a moved login's tokens:

- restore stops on an error: `export::parse` refuses it (not something
  `remuda export` sent, or another format) or `export::restore` fails (the
  store's lock cannot be taken, output cannot be written). restore prints
  "what was received is kept in PATH; `remuda restore PATH` tries it again",
  or, when the store cannot hold the file (unwritable or full), "warning: what
  was received is lost: WHY", then fails with that error unchanged, which
  names no login and no other place.
- Tokens it carried could be neither stored nor set aside. restore prints the
  same line, goes on to the sign-ins, then fails "the tokens carried for
  LOGINS could be neither stored nor set aside here; " followed by "what was
  received is kept in PATH" or, when the store could not hold it, "what was
  received could not be kept, so they are only in the sending machine's store
  or the set-aside file export printed there".

Nothing else keeps it: a restore that goes through keeps nothing, a config.toml
or proxy settings it cannot write included, and a wormhole receive that fails
has received nothing. A file given to `restore FILE` is never copied: when
tokens are lost the error ends "FILE still holds them". When FILE is a
`.received-*` file in the store, restore reads it unsealed and removes it once
it goes through with no tokens lost, or warns that it could not and goes on to
the sign-ins; otherwise it stays.

Then each listed login not stored here yet, and whose account is not stored
here under another name (that is printed), is offered in turn ("Sign
claude/work in again, as me@example.com? [Y/n]"), through the same sign-in as
`remuda login`, which pastes the way it does: by default over SSH or, on
Linux, with no display (`browser::remote`), with `--paste` or `[login] paste =
true`, never with `--no-paste`; Enter opens the link only where a window can
be shown (`browser::displayed`). Pasting lets the browser be anywhere: Claude's code to
paste, Codex's, Grok's and Kimi's device codes. The login is filed only when
its tokens name the account the list says (`Prompt::expect`); another account
is refused, nothing is stored, and its tokens are set aside, as a refresh that
answers for another account does. Its label comes back with it, or is
printed when it cannot be set, and the sign-ins go on. Logins skipped, refused, or
left when the input ends, and all of them with `--no-sign-in`, are printed as
the `remuda login NAME -p CLI --paste` lines to run later.

## To a Mac

A bundle from Linux restores on a Mac as it is: the store, `config.toml` and
the proxy's settings live at the same paths there, and none of them names a
path of its own. The Claude Code logins are signed in again, so they land
where Claude Code reads them, the login Keychain. Over SSH, restore pastes by
default, and a Claude Code login the Keychain already holds needs
`security unlock-keychain` in that shell first
([macos.md](../architecture/macos.md)). `restore FILE` needs neither wyrmyon
nor magic-wormhole: the `age` crate opens the file.

## Sources

- [src/export.rs](../../src/export.rs) `build`, `drop_moved`, `fleet`, `restore`, `keep_received`, `Via`, `Private`
- [src/seal.rs](../../src/seal.rs) `Quiet`
- [src/main.rs](../../src/main.rs) `export`, `restore`
- [crates/remuda-core/src/store.rs](../../crates/remuda-core/src/store.rs) `files`, `put_files`, `set_aside`
- [crates/remuda-core/src/provider.rs](../../crates/remuda-core/src/provider.rs) `portable`
- [src/commands.rs](../../src/commands.rs) `Prompt::expect`
- [Proxy transfer tests](../../src/export.rs) `the_proxy_goes_across_without_its_client_keys`, `restore_force_keeps_the_proxy_client_keys_here`
