# DEC-20261224-97caf4 Three looks share one page, and Slate is one of them

**Kind** Rule

**Status** active

**Who** The maintainer decided to add Slate as a third choice first, that it may become the default later, that it only themes the page, and that the charts stay the same in every look. Its colours, type, spacing, name of each token and the contrast test are Claude's defaults. The theme switch, Sage and Instrument come from DEC-20261218-3296ec, whose commits do not say who asked for them.

**When** 2026-12-24

**What** The theme follows the system until the Auto / Light / Dark switch overrides it. The page has three looks, Sage, Instrument and Slate, picked beside the theme switch. Sage is the default, and stands in for a stored look the page does not know. A look changes tokens and surfaces, never what a screen contains, and the charts keep their layout, series colours and behaviour in all three. Both choices are kept in localStorage (remuda-theme, remuda-skin) and applied in the document head before the page draws. Slate uses untinted greys and keeps colour for status, quota levels, provider marks, chart series, the focus ring and the primary action. Its text meets 4.5:1 on every surface it sits on, in light and dark. Controls that are disabled are dimmed and exempt.

**Why** Applying the stored choice before the first draw keeps the page from drawing in another look first. Offering Slate beside the others lets it be tried before anyone decides on the default. One set of screens under three themes leaves one page to maintain and test. With no colour in the surfaces, the colour that remains is information.

**Where** `web/src/looks.ts#LOOKS` `web/src/components/SkinSwitch.tsx#SkinSwitch` `web/src/components/ThemeSwitch.tsx#ThemeSwitch` `web/src/components/Choice.tsx#Choice` `web/src/styles.css` `web/serve.html`

**Tests** `web/src/looks.test.ts` runs the head script for every look and for stored values it does not know, checks Slate's text and surface pairs at 4.5:1 in light and dark, and checks that its greys have no tint. `web/vitest.config.ts` lets it read the stylesheet. No automated test covers the switches or the colours of Sage and Instrument.

**Evidence** brain/features/web-page.md describes the looks and the storage keys. The branch feature/slate-look added Slate on 2026-12-24.

**Revisit** When the maintainer picks the default look, or if appearance should follow the user across browsers, in which case it belongs in config.toml.

**Supersedes** DEC-20261218-3296ec
