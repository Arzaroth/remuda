# DEC-20261218-de1b08 A sidecar says which tokens it describes

**Kind** ADR

**Status** active

**Who** Raised as issue #3 in a review round; the maintainer committed the fix in 74bc37d. The repository does not record who reported the issue.

**When** 2026-09-28

**What** The sidecar records the digest of its credential file. A sidecar whose digest does not match is treated as torn and repaired by asking the provider whose tokens they are.

**Why** A credential and its sidecar cannot be written in one rename without breaking the layout TokenGauge reads, so a torn write must be detected, not trusted.

**Where** `crates/remuda-core/src/store.rs#digest` `crates/remuda-core/src/store.rs#Store.write_pair` `crates/remuda-core/src/ops.rs#heal`

**Tests** `crates/remuda-core/src/store.rs#a_sidecar_written_for_other_tokens_is_caught` `crates/remuda-core/src/store.rs#a_sidecar_without_a_digest_is_replaced_before_the_credential` `crates/remuda-core/src/ops.rs#a_torn_credential_is_relabelled_for_the_account_it_holds` `crates/remuda-core/src/ops.rs#an_unidentified_torn_credential_is_not_switched_to`

**Evidence** Retired register entry of the same name (01286a1, 2026-09-28). Commit 74bc37d closes issue #3.

**Revisit** If TokenGauge's layout allows one file per credential.

**Alternatives** Writing both in one rename would break the two-file layout TokenGauge reads.

**Consequences** Every write updates the digest, and a mismatch costs a provider call to identify the tokens.
