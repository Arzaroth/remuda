# DEC-20261218-2d7e7c Releases are signed with a committed release key

**Kind** ADR

**Status** active

**Who** The maintainer committed the key on branch feature/packages (733b6fe). Holding the secret half and its revocation certificate is the maintainer's role.

**When** 2026-10-21

**What** `packaging/remuda.asc` is the public release key (Ed25519, sign-only, no expiry). The release workflow signs the `.rpm`s, writes a detached signature beside each Arch package, ships the public key, and signs `SHA256SUMS`. With the public key committed, a release refuses to publish without the secret or with a secret that is not that key. Pull request rehearsals are unsigned, and the `.deb` is not signed.

**Why** Releases go out signed so a user can check that an archive or package came from the maintainer. Committing the public half lets the workflow refuse a wrong or missing secret. A pull request never sees the secret, and apt checks repositories, not files.

**Where** `packaging/remuda.asc` `.github/workflows/release.yml`

**Tests** `.github/workflows/release.yml` verifies sums and signatures in its verify job before publishing. No unit test covers signing.

**Evidence** Commit 733b6fe 'remuda's release key, so releases go out signed' on 2026-10-21. brain/architecture/distribution.md, section Signing.

**Revisit** If the key is rotated or revoked, or packages move to a signed repository.

**Alternatives** Unsigned releases rely on HTTPS and checksums alone.

**Consequences** Losing the secret half blocks releases until a new key is committed, and the `.deb` stays unsigned.
