# DEC-20261218-8042f9 The page redraws from the server's state, newest load only, never under an editor

**Kind** Rule

**Status** active

**Who** The maintainer committed the editor guard in 9b674a3 and the newest-load rule on branch feat/live-page (75a2b1c). The commits do not say who first reported either problem.

**When** 2026-09-27

**What** The page holds no state of its own beyond what `/api/state` returns. Every action posts to the server, shows its answer as a toast (an error for 7 s, anything else for 3.5 s) and reloads the state. Only the newest load is drawn. A reload is skipped while an editor is open, a confirmation is armed or an input in the list has the focus.

**Why** The minute refresh re-rendered the list and took a half-typed label, rename or import name with it (9b674a3). A slower, older state load overwrote a newer one once several sources triggered reloads (75a2b1c).

**Where** `web/src/state.ts#load` `web/src/state.ts#reload` `web/src/state.ts#act` `web/src/state.ts#toast` `web/src/components/Toast.tsx#Toast` `web/src/types.ts`

**Tests** No automated test covers the load order or the editor guard; `web/package.json` type-checks `web/src/types.ts` against its users in the build script.

**Evidence** 9b674a3 'the minute refresh leaves an open editor alone' (2026-09-27) and 75a2b1c 'one event stream per browser, and the newest state wins' (2026-10-03). brain/architecture/web.md describes the reloads and when they are held.

**Revisit** If the state grows large enough that partial updates are needed.
