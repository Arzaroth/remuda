# DEC-20261218-47287a The page makes no external requests

**Kind** Rule

**Status** active

**Who** The maintainer stated it in the first brain (7db12c0) and kept it through the Solid port. The commits do not say who first proposed it.

**When** 2026-09-28

**What** The page loads nothing from outside the binary: its fonts (Archivo and Schibsted Grotesk, Latin subsets, from fontsource), the provider marks and the action icons are inlined into the single built file.

**Why** The reason is unknown; the register and brain state the rule without one. It matches the page-build decision, which keeps everything the page runs inside the binary so it cannot drift from the API.

**Where** `web/src/components/Icon.tsx#Icon` `web/src/styles.css` `web/src/icons.ts#ICONS` `web/vite.config.ts`

**Tests** No automated test checks for external requests; `web/vite.config.ts` inlines every asset into one file through vite-plugin-singlefile.

**Evidence** 7db12c0 (2026-09-28) 'one self-contained file, no external requests'. brain/architecture/web.md lists what is inlined, and THIRD-PARTY.md the fonts and marks with their licences.

**Revisit** If the page needs a remote asset, which would also need a privacy and integrity review.
