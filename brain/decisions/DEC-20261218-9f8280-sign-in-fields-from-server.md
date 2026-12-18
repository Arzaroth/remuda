# DEC-20261218-9f8280 A sign-in's extra fields come from the server, and a secret starts empty

**Kind** Rule

**Status** active

**Who** The maintainer committed it in the API key providers work (98bd6a6, merged as PR 87, with a Claude co-author). The commits do not say who first proposed it.

**When** 2026-11-11

**What** A sign-in that asks for more than its key lists its fields in the answer to `/api/login`. The page draws a choice as a select on its default, or on the value the login was stored with when it is signed in again, and free text as an optional secret input that always starts empty. Only the fields asked for are sent, trimmed, a blank choice back on its default.

**Why** The provider decides what it needs (MiniMax's region, OpenRouter's management key), so the page draws whatever is asked without knowing the provider. Why a stored secret is never put back into the input is not stated beyond the test name ('never on a secret'); the reason is unknown.

**Where** `web/src/signin.ts#seeded` `web/src/signin.ts#answers` `web/src/signin.ts#heading` `web/src/components/AddAccount.tsx#AddAccount`

**Tests** `web/src/signin.test.ts` starts every choice on its default and every text empty, signs a login in again on its stored region but never on a secret, and sends only the fields it asked for.

**Evidence** 98bd6a6 'the add form asks a sign-in's fields beside the key' (2026-11-11). brain/features/web-page.md describes the fields.

**Revisit** If a field needs validation the server cannot express as choices.
