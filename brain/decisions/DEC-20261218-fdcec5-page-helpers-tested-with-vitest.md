# DEC-20261218-fdcec5 The page's decisions are plain helpers tested with Vitest

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch feat/ui-refresh (3505e21). The commits do not say who first proposed it.

**When** 2026-10-08

**What** What the page decides (which figures a login shows, what a confirmation names, the click timing and similar) lives in plain TypeScript modules beside the components, tested by Vitest in Node over `web/src/**/*.test.ts`. CI and the local test script run them before building the page.

**Why** The commit names these helpers as what the page decides with, so they are what is tested, and CI runs them before building the page so a wrong decision fails before it is compiled into the binary.

**Where** `web/vitest.config.ts` `.repo/test`

**Tests** `.github/workflows/ci.yml` runs pnpm test in web/ before the build.

**Evidence** 3505e21 'cover the page's formatting, usage and confirmations' (2026-10-08): 'Vitest runs over the helpers the page decides with ... CI runs them before building the page.'

**Revisit** If component behaviour needs a browser test environment.
