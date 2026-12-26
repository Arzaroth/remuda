# DEC-20261226-9abf2a Keep a pending Codex installation safe during sign-in retries

**Kind** ADR

**Status** active

**Who** Codex chose a bounded extension to the existing private installation marker to protect the maintainer's same-account renewal flow.

**When** 2026-12-26

**What** Keep the existing single digest format for a normal rotation. If the previous marker protects the exact live and stored pair for this seat, retain that digest alongside the new pair until installation succeeds. Accept at most two lowercase 64-digit hexadecimal digests separated by a single newline. Each retry retains only the pair that still matches the store.

**Why** An install can leave the live login behind the store. A retry that fails before replacing the stored credentials must keep the original pair protected. A failure after replacement must protect the new pair, even when both tokens expire together.

**Where** `crates/remuda-core/src/ops.rs#install_marker` `crates/remuda-core/src/ops.rs#mark_rotation` `crates/remuda-core/src/ops.rs#pending_rotation` `crates/remuda-core/src/capture.rs#persist_login`

**Tests** `crates/remuda-core/src/capture.rs#failed_sign_in_retry_preserves_the_pending_codex_installation` `tests/cli.rs#an_invalid_marker_defers_recovery_without_spending_the_grant_or_budget`

**Evidence** PR #144, final review of 47f3c7c. The synthetic retry test on that commit restored stale live credentials during sync.

**Revisit** If Codex changes how it installs credentials or Remuda can commit both files in one transaction.

**Alternatives** Refusing a new sign-in would leave the user waiting for recovery. Restoring the previous marker on error would miss an interruption between writes.

**Consequences** Normal markers stay compatible. Older versions refuse a two-digest marker while a retry is pending. The credential and sidecar formats stay unchanged.
