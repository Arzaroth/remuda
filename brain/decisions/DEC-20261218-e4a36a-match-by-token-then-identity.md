# DEC-20261218-e4a36a Match by token, then by who the tokens say they are

**Kind** Rule

**Status** active

**Who** The maintainer committed the change in 414a80b and documented it in 136e530 after a review of the first version. The commits do not say who first proposed it.

**When** 2026-09-28

**What** Matching the live login to a credential tries the refresh and access tokens first. When they have rotated, it asks `Provider::identify` whose tokens they are and files them under that account's credential. Offline, nothing is copied and `use` refuses to switch away unless `--discard` is given. `import` asks the same question before storing and trusts the CLI's files offline only while nothing is stored to collide with.

**Why** The account the CLI's files name cannot be trusted: for Claude it is `.claude.json`, a different file from the tokens, and it lags them whenever another session or tool writes one and not the other. Filing tokens under the wrong name destroys a credential. Leaving them unfiled, as an earlier version did, left the rightful credential holding a spent token.

**Where** `crates/remuda-core/src/ops.rs#sync_live_files` `crates/remuda-core/src/provider.rs#Provider.identify` `crates/remuda-core/src/ops.rs#guards_live` `src/commands.rs#import` `crates/remuda-core/src/capture.rs#import`

**Tests** `crates/remuda-core/src/ops.rs#a_stale_account_block_does_not_file_tokens_under_the_wrong_name` `crates/remuda-core/src/ops.rs#an_unconfirmed_account_match_copies_nothing` `crates/remuda-core/src/ops.rs#tokens_confirmed_as_another_stored_account_are_filed_there` `tests/cli.rs#a_login_nobody_stored_is_not_switched_away_from_unless_discarded` covers the offline refusal and the discard override.

**Evidence** Retired register entry of the same name, which replaced 'Match by token, then by confirmed account id' in 136e530 on 2026-09-28. `identify` was introduced in 414a80b ('tokens go to the account they belong to, confirmed') the same day.

**Revisit** If a provider starts putting a trustworthy account id next to its tokens.
