# DEC-20261218-3296ec Theme and look follow the viewer's browser

**Kind** Rule

**Status** superseded

**Who** The maintainer committed the theme switch on branch feature/page-redesign (97135e6) and the second look there too (c1adb3c, 69bb39c). The commits do not say who asked for either.

**When** 2026-09-29

**What** The theme follows the system until the Auto / Light / Dark switch overrides it. The page has two looks, Sage and Instrument, picked under the theme switch. Both choices are kept in localStorage (remuda-theme, remuda-skin) and applied in the document head before the page draws. Text colours meet a 4.5:1 contrast in light mode.

**Why** Applying the stored choice before the first draw keeps the page from drawing in the other theme first, which is what 97135e6 states ('applied before the page draws'). The contrast floor comes from the accessibility pass in a3de215. The reason for offering a second look is unknown; c1adb3c has no body.

**Where** `web/src/components/ThemeSwitch.tsx#ThemeSwitch` `web/src/components/SkinSwitch.tsx#SkinSwitch` `web/src/looks.ts#LOOKS` `web/src/components/Choice.tsx#Choice` `web/src/styles.css` `web/serve.html`

**Tests** No automated test covers the switches or the colours; `web/package.json` type-checks the components in its build script.

**Evidence** brain/features/web-page.md describes both switches and the storage keys. 97135e6 (2026-09-29) added the remembered theme; c1adb3c (2026-10-22) added the looks; a3de215 made good and warning text meet 4.5:1 and turned the CLI picker into a radio group; c03ccf8 (2026-11-01) put the theme choices on one line with the look.

**Revisit** If appearance should follow the user across browsers, in which case it belongs in config.toml.
