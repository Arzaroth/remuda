# DEC-20261224-5ea378 The sidebar groups its places under headings

**Kind** Rule

**Status** active

**Who** The maintainer asked for the entries to be grouped under short headings in every look, so that the CLIs, the usage pages, the API proxy and the system pages read as separate sets. The heading names, what each one holds, Overview's place and the tighter spacing are Claude's defaults.

**When** 2026-12-24

**What** Overview stands alone at the top. Under it come four labelled groups: CLIs; Figures, with Usage and Quota; Access, with Routing and the API proxy; System, with Log, Status and Versions. CLIs lists the CLIs in use, and every CLI remuda knows while none is. Each heading names its group for assistive technology. On a narrow screen the menu keeps the same groups in the same order, Overview included, where the CLIs used to come first.

**Why** Usage and Quota both show TokenGauge's figures. Routing decides which logins a project or an API alias may use, and the API proxy is where those aliases are served, so both are about who gets in. Overview first on a narrow screen keeps it from reading as one of the CLIs, and matches the order a keyboard or a screen reader follows.

**Where** `web/src/components/Sidebar.tsx#NavGroup` `web/src/components/Sidebar.tsx#PlaceLink` `web/src/components/Sidebar.tsx#Sidebar` `web/src/styles.css`

**Tests** No automated test covers the sidebar. `web/package.json` type-checks it in the build script, and `web/src/hash.test.ts` covers the routes it links to.

**Evidence** brain/features/web-page.md lists the groups. Five CLIs with every group fit a window 900 px high without scrolling, where the ungrouped list took 982 px.

**Revisit** If a place fits none of the groups, or a group is left with one entry.
