# DEC-20261218-9b0ba5 The Status page shows the doctor's vitals

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch feature/doctor (75b497a). The commits do not say who first proposed it.

**When** 2026-11-02

**What** The state carries `remuda doctor`'s vitals, made with the running serve as the service and no current directory. Status shows one row per vital with its fix and items, and the sidebar's Status dot takes the worst level, coloured only for a warning or a bad one. A detail about a time is worded from the page's clock.

**Why** The page and the CLI then check the same things in one place. A vital carries the time it stands for so a state sent minutes ago still says how long ago correctly.

**Where** `web/src/vitals.ts#worst` `web/src/vitals.ts#detail` `web/src/components/Health.tsx#Health` `web/src/components/Health.tsx#healthTone` `src/doctor.rs#vitals`

**Tests** `web/src/vitals.test.ts` takes the most serious level, colours the dot only for warn and bad, and words a time from now rather than from when it was sent.

**Evidence** 75b497a 'the Status page shows remuda doctor's vitals' (2026-11-02) replaced the timer and last-refresh fields. brain/features/doctor.md, section On the page.

**Revisit** If a vital needs the page's own context, such as the browser's directory.
