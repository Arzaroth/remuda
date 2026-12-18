# DEC-20261218-1bafc6 The sidebar flags a newer release of remuda or TokenGauge

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branches feature/versions-page (cdc5663) and feature/update-dot (49eec50, 2e5dfc4). The commits do not say who first proposed it.

**When** 2026-11-02

**What** Versions shows a card each for remuda and TokenGauge with the installed and latest release; how each is updated, and what a packaged binary shows, is DEC-20261218-26dc39. The sidebar's Versions entry carries a dot while either has a newer release; it asks when the page opens and every 30 minutes, answered from the server's cache of GitHub's reply.

**Why** The dot, per 49eec50's title, shows from the sidebar that an update is available.

**Where** `web/src/components/Versions.tsx#Versions` `web/src/updates.ts#pending` `web/src/updates.ts#noteVersions` `web/src/components/Sidebar.tsx#Sidebar` `src/versions.rs#check`

**Tests** `web/src/updates.test.ts` names the tools that have a newer release.

**Evidence** cdc5663 (2026-11-02) 'A card per tool ... and an Update button, unless a package manager owns the binary'; 49eec50 (2026-11-04) added the dot. brain/features/web-page.md describes the cache and intervals.

**Revisit** If remuda ships through a channel whose updates the page can drive.
