# DEC-20261218-5858e5 The page is a sidebar of places, picked by the address hash

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch feature/page-redesign (c1adb3c, a3de215). The commits do not say who first proposed it.

**When** 2026-10-22

**What** The page shows a sidebar of places and one page for each, picked by the address hash (`#/`, `#/cli/<id>`, `#/usage`, `#/quota`, `#/routing`, `#/proxy`, `#/status` and their tabs). The token, which also travels in the hash, is read only from a hash that does not start with `#/`. An unknown route falls back to the overview.

**Why** Routes in the hash make the browser's back button and a bookmark work, and keeping routes and the token apart by their prefix means navigating never reads a route as a token or a token as a route.

**Where** `web/src/hash.ts#parse` `web/src/hash.ts#href` `web/src/hash.ts#tokenIn` `web/src/route.ts#go` `web/src/App.tsx#App` `web/src/components/Sidebar.tsx#Sidebar`

**Tests** `web/src/hash.test.ts` reads back every route it writes, falls back to the overview, and takes a token hash while leaving a route alone.

**Evidence** brain/features/web-page.md describes the places and the hash. hash.ts arrived in a3de215 and the sidebar layout in c1adb3c, both on 2026-10-22; hash.test.ts in 0794aaa ('routes read back what they write').

**Revisit** If the page gains server-side routes or needs history entries the hash cannot express.
