# DEC-20261218-d08306 The page is built from `web/` by `cargo`

**Kind** ADR

**Status** active

**Who** The maintainer committed the change on branch chore/page-built-at-compile-time (c660541). The choice of Solid follows codegauge, another of the maintainer's projects. The commits do not say who proposed the move away from a committed bundle.

**When** 2026-10-27

**What** The page is a Solid and TypeScript app under `web/`, built by Vite into the single `serve.html` that `serve.rs` compiles in. `build.rs` runs that build, so building remuda from source needs Node and pnpm.

**Why** The page outgrew one hand-written file. The built file used to be committed to spare that, but every page change then carried a minified bundle through review. A page separate from the binary can drift from the API it calls and would need its own signature check. Solid was picked over Svelte because codegauge's page already uses it with the same Vite setup.

**Where** `build.rs` `src/serve.rs#PAGE` `web/serve.html` `web/vite.config.ts` `web/package.json` `web/pnpm-lock.yaml` `web/pnpm-workspace.yaml` `web/tsconfig.json` `web/.gitignore` `web/src/main.tsx`

**Tests** `.github/workflows/ci.yml` builds the page as part of every cargo build; there is no dedicated test of the build script.

**Evidence** Retired register entry of the same name, which replaced 'The page is built from `web/`, and the build is committed' (e11e94b, 2026-10-09) in c660541 on 2026-10-27.

**Revisit** If the page needs to ship or update separately from the binary.

**Alternatives** Committing the built bundle put minified code through review. Fetching the page at install or run time lets it drift from the API and needs a signature check. Svelte was considered and not chosen.

**Consequences** Building from source needs Node and pnpm, and `pnpm --dir web install --frozen-lockfile` must run before cargo.
