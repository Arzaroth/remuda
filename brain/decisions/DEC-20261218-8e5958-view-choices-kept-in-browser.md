# DEC-20261218-8e5958 View choices are kept per browser

**Kind** Rule

**Status** active

**Who** The maintainer committed the first remembered pick on branch feat/ui-refresh (9c574ea) and later choices on their feature branches. The commits do not say who first proposed it.

**When** 2026-10-08

**What** Choices that only change how the page shows things, such as the window a tile shows, weighted or absolute sums, the order of a CLI's logins, the Quota and Automation views and the proxy protocol, are kept in the browser's localStorage, never in config.toml. Reading or writing them never fails the page.

**Why** The commits record the choice to keep these in the browser but not why; the reason is unknown. Each such choice changes only what the page shows, not what remuda does, so nothing else reads it.

**Where** `web/src/storage.ts#remembered` `web/src/storage.ts#remember` `web/src/components/Strip.tsx#Weighting` `web/src/components/Group.tsx#Logins`

**Tests** No automated test covers storage; `web/package.json` type-checks its users in the build script.

**Evidence** 9c574ea (2026-10-08) keeps the CLI tab pick in the browser; 97135e6 (2026-09-29) does the same for the tile's window; 5afe38c keeps the weighting per CLI. brain/features/web-page.md lists each localStorage key.

**Revisit** If users want the same view on several machines.
