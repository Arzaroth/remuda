# DEC-20261218-fe9505 No secret on a command line

**Kind** Rule

**Status** active

**Who** The maintainer committed it in 6e73bb6 and documented it in 136e530. The commits do not say who first proposed it.

**When** 2026-09-28

**What** The browser is handed a 0600 redirect file under `$XDG_RUNTIME_DIR` instead of a URL carrying the page token or a sign-in state.

**Why** Every local user can read another's command lines in `/proc`, and a browser started by `xdg-open url` keeps that URL in its arguments for its whole session.

**Where** `src/browser.rs#redirect_file` `src/browser.rs#redirect_page` `src/browser.rs#open` `src/paths.rs#runtime_dir`

**Tests** `src/browser.rs#the_redirect_page_quotes_the_url_for_both_of_its_uses` covers the redirect page. No test inspects a launched browser's arguments.

**Evidence** Retired register entry of the same name (136e530, 2026-09-28). Commit 6e73bb6 'no token or sign-in state on a command line' the same day.

**Revisit** If browsers accept a URL through a channel other than their arguments.
