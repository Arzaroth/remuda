# Glossary

**Provider**: one coding CLI remuda keeps logins for (`claude`, `codex`). The
`Provider` trait is everything remuda needs to know about it. Its id is the
directory name in the store and the prefix in `provider/name`.

**Credential**: one stored login: a credentials file and its sidecar, under a
name. Called an *entry* in the code (`store::Entry`).

**Routing policy** grants access to specific verified accounts, individually
or through groups. The [routing resolver](features/routing.md) intersects
all applicable policies before using quota figures to choose a login.

**Model alias** gives a scoped proxy client one stable name for an ordered
list of provider and model pairs, or, when passthrough, for the model its
own name is. The key and the alias each impose a policy. A key may name
several aliases and one of them as its **fallback**, which answers every
other model.

**Live login**: what the CLI is signed into right now, read from the CLI's own
files (`Provider::live`). It is not stored until someone imports it.

**Active credential**: the stored credential the live login belongs to. `ls`
marks it with `*`; the page marks it "active".

**Unstored**: a live login no stored credential matches. Switching away from it
would lose it, so `use` refuses unless given `--discard`.

**Sync back**: copying the live login's current tokens into the credential it
belongs to (`ops::sync_live`). Every command does it first.

**Identify**: asking whose tokens these really are (`Provider::identify`):
Claude's profile endpoint, or the claims inside Codex's own tokens. Never a
file beside the tokens, which can lag them.

**Seat**: a Codex account: one person in one ChatGPT workspace
(`chatgpt_account_user_id`). The workspace id alone is shared by every seat of a
Team plan.

**Foreign login**: a live login remuda cannot store, such as a Codex API key. A
switch asks for `--discard` before replacing it.

**Unreadable**: a CLI whose login files could not be read. Listed as such, and
left out of refresh, since which of its credentials is active is unknown.

**Unverified**: a credential whose sidecar was written for other tokens than
the ones beside it (its `credsDigest` does not match). Re-identified at the
start of the next sync; until then nothing uses it.

**Directories record**: `<store>/.dirs.json`, where interactive commands note
where they found each CLI's login, so the scheduled refresh can tell it is
looking elsewhere.

**Set aside**: tokens no stored login holds, kept in
`.set-aside-<account>-<ms>.json` instead of dropped: those a refresh rotated
for an account other than the credential's, a moved login's once `export`
removes it, those `restore` carried for a provider it knows and that renews
them but could not store, those a stored login held when `restore --force`
replaced it (an API key too), and a
restore sign-in that turned out to be another account.

**Sidecar**: `<name>.meta.json` beside a credential: account id, email, capture
time, label, and for Claude the `oauthAccount` block.

**Account id**: the stable identity of a login. Claude's `accountUuid` in one
organization (`<accountUuid>__<organizationUuid>`), Codex's seat. Tokens rotate; this does not.

**Pending login**: a sign-in the browser has been sent to and that has not
finished (`provider::PendingLogin`). Claude's finishes with a callback or a
pasted code, Codex's with a callback or a device code.

**Sign-in field**: an answer a pending login asks for beside its code
(`provider::Field`), stored in the credential under its name: MiniMax's
`region`, OpenRouter's `management` key. A choice defaults to its first value;
free text may be left out. Avoid: option, extra, parameter.

**Slot**: an entry of opencode's store (an `auth.json` key, a `credential`
row's `integration_id`) a key provider reads its key from, in the CLI's order;
the first holding a key is the live login (`ApiKey::slots`). Avoid: entry
(ambiguous with the JSON), integration (opencode's word for one).

**Region**: which MiniMax host a key answers on, `global` or `cn`, named by
`MINIMAX_REGION` or by the slot holding the key. Avoid: zone, locale.

**Portable login**: one whose tokens work from two machines at once
(`Provider::portable`): an API key, or Cursor's or Antigravity's, whose refresh
has not been seen to rotate the refresh token. `remuda export` copies those and lists the rest to sign in
again on the new machine.

**Store**: the directory of credentials, `$REMUDA_STORE` or
`$XDG_DATA_HOME/remuda/credentials`.

**Qualified name**: `provider/name`, e.g. `codex/work`.

**Run session**: a CLI `remuda run` started on a stored login in a directory
of its own, which holds that login in use until it exits. Not the CLI's own
sessions, which auto mode waits out for Codex.

**Pin**: a login `.remuda.toml` names for a CLI in a directory and below.

## Sources

- [crates/remuda-core/src/provider.rs](../crates/remuda-core/src/provider.rs)
- [crates/remuda-core/src/store.rs](../crates/remuda-core/src/store.rs)
- [crates/remuda-core/src/ops.rs](../crates/remuda-core/src/ops.rs)

**Usual week**: what the pool of a CLI's logins spends in each hour of the
week, averaged over the hours on record (`quota.ts` `usual`). Quota projects
with it by default, and its sum is what a week needs of the pool.
