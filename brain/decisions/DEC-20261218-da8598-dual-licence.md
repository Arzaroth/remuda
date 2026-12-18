# DEC-20261218-da8598 License remuda under MIT or the WTFPL

**Kind** Rule

**Status** active

**Who** The maintainer chose the licence in the first commit a34f25a.

**When** 2026-09-25

**What** remuda and its library crates are dual-licensed: a user may take either the MIT License or the WTFPL version 2. Each crate manifest declares `MIT OR WTFPL`.

**Why** Unknown. The repository never states the reason; the maintainer's other tools (TokenGauge, TailGauge, selvedge, Inferfolio) carry the same pair of licences.

**Where** `LICENSE` `LICENSE-MIT` `LICENSE-WTFPL` `Cargo.toml`

**Tests** No automated check. `scripts/package.sh` and `.github/workflows/release.yml` copy the licences into every archive and package.

**Evidence** Commit a34f25a 'crate skeleton and licences' on 2026-09-25 added all three licence files and the manifest field. The sibling repositories' LICENSE files use the same wording.

**Revisit** If a dependency's licence becomes incompatible with either option.
