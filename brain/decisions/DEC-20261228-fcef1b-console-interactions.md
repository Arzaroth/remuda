# DEC-20261228-fcef1b Inspect accounts, access settings and system activity in place

**Kind** Rule

**Status** active

**Who** The maintainer asked for the remaining screens to receive the same attention to presentation, interaction and motion. Codex chose the grouping, filters and interaction details.

**When** 2026-12-28

**What** The login list filters locally without discarding edits. Sorting and changing login priority animate the rows that move. Timed schedules show the hours they cover. Routing links to its draft sections and shows matched policies in the launch preview. The two access pages separate network setup from client and sign-in controls. Sign-in shows the host and reports progress. Log combines local filters, Status isolates a severity and Versions opens the selected tool's notes. Movement respects reduced motion.

**Why** Looking for a login should preserve work in progress. Draft counts and a preview make it easier to follow a project to its policy. Separating network controls helps distinguish exposing a listener from configuring a client. Operators can narrow a long list without losing the totals or leaving the page.

**Where** `web/src/components/Find.tsx#Find` `web/src/motion.ts#reorder` `web/src/components/Group.tsx#Logins` `web/src/components/AutoMode.tsx#TimeBand` `web/src/components/Routing.tsx#Routing` `web/src/components/Proxy.tsx#Proxy` `web/src/components/Remote.tsx#Remote` `web/src/components/AddAccount.tsx#AddAccount` `web/src/components/SignIn.tsx#SignIn` `web/src/components/Health.tsx#Health` `web/src/components/Versions.tsx#Versions` `web/src/components/Log.tsx#Log` `web/src/log.ts#days` `web/src/styles.css`

**Tests** `web/src/log.test.ts` covers combined filters. `web/src/config.test.ts` covers schedule hours and ordering. `web/src/routing.test.ts` covers draft changes. `web/src/vitals.test.ts` and `web/src/notes.test.ts` cover diagnostic and release text.

**Evidence** Maintainer follow-up on 2026-12-28. Tested the embedded build in Chromium using synthetic accounts and mock endpoints. Checked filtering during a rename, reordering, preview navigation, the key and password forms, pairing, check filtering and release navigation at desktop and phone widths.

**Revisit** If the log moves to server pagination, schedule ranges change or the routing editor gains separately saved drafts.
