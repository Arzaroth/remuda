# DEC-20261218-35cd86 A scheduled refresh records what it did for the page

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch feature/page-redesign (85e84c0). The commits do not say who first proposed it.

**When** 2026-09-29

**What** A scheduled refresh writes `<store>/.last-refresh.json`: when it ran, what it refreshed, and as problems the CLIs it skipped, the report's lines and any error that ended the run. Interactive runs, and a run with no store at all, record nothing. The page's health line reads it.

**Why** The page can then say whether the inactive logins are being kept fresh.

**Where** `src/runs.rs#record` `src/runs.rs#Run.of` `src/runs.rs#last`

**Tests** `src/runs.rs#a_run_keeps_what_it_refreshed_and_everything_that_went_wrong`

**Evidence** Commit 85e84c0 on 2026-09-29. brain/features/refresh.md describes the record.

**Revisit** If the page needs a history of runs rather than the last one.
