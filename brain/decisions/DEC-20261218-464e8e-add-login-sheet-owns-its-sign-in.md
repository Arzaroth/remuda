# DEC-20261218-464e8e Add a login is one sheet that owns its sign-in

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branches feature/page-redesign (a3de215), feature/sign-in-again (f7856d3) and feature/open-add (7304562, with a Claude co-author). The commits do not say who first proposed it.

**When** 2026-10-22

**What** Add a login is a dialog whose state lives in its own module, opened from the sidebar, from a CLI's page, to sign a login in again, or when the URL carries the add query that remuda open writes. Closing it cancels the sign-in it started.

**Why** Closing the dialog is how a user abandons a sign-in, and a3de215 made it cancel the sign-in it started rather than leave it pending; the commit gives no further reason. Keeping the sheet's state in one module (f7856d3) lets every entry point open the same sheet.

**Where** `web/src/sheet.ts#openSheet` `web/src/sheet.ts#closeSheet` `web/src/components/AddAccount.tsx#AddAccount` `web/src/hash.ts#wantsAdd`

**Tests** `web/src/hash.test.ts` reads the query remuda open writes and nothing else. No automated test closes the dialog during a sign-in.

**Evidence** a3de215 (2026-10-22), f7856d3 'the sign-in sheet's state lives in its own module' (2026-10-23), 7304562 'the page opens the add-account sheet when the URL asks' (2026-11-07).

**Revisit** If sign-ins can continue in the background, for example a device code polled by the server.
