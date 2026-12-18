# DEC-20261218-474994 A timer refreshes inactive logins every half hour

**Kind** Rule

**Status** active

**Who** The maintainer committed the timer with the first release in d9c5026. The commits do not say who chose 30 minutes.

**When** 2026-09-25

**What** `remuda-refresh.timer` runs `remuda refresh --scheduled` every 30 minutes, catching up after sleep (`Persistent=true`). `refresh` renews each inactive credential whose access token expires within 60 minutes by default.

**Why** A stored credential nobody refreshes goes stale, and Claude's refresh token eventually expires too, so anything reading the store, TokenGauge first, needs the inactive ones kept fresh. Why 30 minutes was chosen is unknown; it is shorter than the 60 minute window, so each token is seen at least once before it expires.

**Where** `systemd/remuda-refresh.timer` `src/commands.rs#refresh`

**Tests** `src/units.rs#every_unit_the_release_ships_is_carried` and `tests/packaging.rs#every_unit_is_in_the_deb_and_the_rpm_and_checked_there` check the timer ships. No test asserts the interval.

**Evidence** Commit d9c5026 on 2026-09-25 added the timer. brain/features/refresh.md describes it.

**Revisit** If token lifetimes shrink below the timer interval.
