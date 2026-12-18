# DEC-20261218-6fb53d Release notes are drawn as text with only bold, code and web links

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch feature/versions-page (cdc5663). The commits do not say who first proposed it.

**When** 2026-11-02

**What** The notes of each release come from the CHANGELOG section GitHub's release carries, up to the first level-two heading. Level-three headings become labels, and only bold, inline code and http or https links are rendered; anything else is text.

**Why** The notes are fetched from GitHub at run time, outside the binary. The commit does not state why the rendering is limited; the reason is unknown, though limiting it means no release text reaches the page as markup.

**Where** `web/src/notes.ts#sections` `web/src/notes.ts#spans` `web/src/components/Versions.tsx#Versions`

**Tests** `web/src/notes.test.ts` reads each section, keeps text before any heading, and renders bold, code and web links only.

**Evidence** cdc5663 (2026-11-02). brain/features/web-page.md, the Versions entry, describes notes.ts.

**Revisit** If release notes need images or tables.
