# DEC-20261225-28a1e5 Ardia opens a login's own profile with `--data-dir`

**Kind** Rule

**Status** active

**Who** The user asked for Ardia on 2026-12-25. The agent adding it chose the flag after testing it.

**When** 2026-12-25

**What** With `--window profile`, remuda passes Ardia the login's profile directory as `--data-dir=` and not as `--user-data-dir=`, which the other Chromium browsers get.

**Why** Ardia finds its running copy by its data folder. Given only `--user-data-dir`, a second launch hands the link to the copy already running, which opens it in the normal profile, so the sign-in would replace the session there. With `--data-dir` a separate copy starts with its own cookies.

**Where** `src/browser.rs#arguments`

**Tests** `src/browser.rs#each_family_is_asked_for_its_window_its_own_way`

**Evidence** Ardia 0.2.53 for Linux x64, run on 2026-12-25 with a local page that sets a cookie. With Ardia already running, `--user-data-dir` sent the normal profile's cookie and left the new directory without a profile. `--data-dir` sent no cookie, with Ardia running and not. `--incognito` sent none either way.

**Revisit** When Ardia starts a separate copy for `--user-data-dir` alone.
