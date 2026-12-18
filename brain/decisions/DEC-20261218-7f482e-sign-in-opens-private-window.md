# DEC-20261218-7f482e Sign-in opens a private window

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch fix/private-signin (7ecccfa, 1a957f4). The commits do not say who first proposed it.

**When** 2026-09-29

**What** remuda opens the sign-in page in a private window of the default browser itself when it knows the browser's flag. Any other browser gets `xdg-open` and a hint to use a private window. When remuda cannot open the private window itself, the page opens the link in a tab of its own browser only when the configured window is normal, and otherwise says to open it by hand.

**Why** Signing in as a second account in the browser's normal profile signs its claude.ai or ChatGPT session over to that account. A hint on the page came too late, because the page had already opened a normal tab, and a page cannot ask for a private window, so the server does it. A wrong flag could open nothing at all.

**Where** `src/browser.rs#private_flag` `src/browser.rs#is_private` `src/browser.rs#choose` `web/src/signin.ts#opening`

**Tests** `src/browser.rs#a_known_default_browser_is_launched_with_its_private_flag` `web/src/signin.test.ts` opens where remuda says it does.

**Evidence** Retired register entry of the same name, added in 1a957f4 on 2026-09-29. Commit 7ecccfa lists the Chromium family, Firefox and LibreWolf. 600d1b3 (2026-12-05) stopped the page from falling back to its own tab, which carries the session the private window keeps apart.

**Revisit** When a supported browser changes its private-window flag.
