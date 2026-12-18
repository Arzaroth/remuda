# DEC-20261218-5e404f Another program's files are read where and how that program reads them

**Kind** Rule

**Status** active

**Who** The maintainer committed it on branch feature/page-redesign (74baac6, 8e54c1c) and on feature/page-parity (8c08437). The commits do not say who first proposed it.

**When** 2026-09-29

**What** remuda finds TokenGauge's snapshot through TokenGauge's own config, `TOKENGAUGE_CONFIG` and its default cache file, and looks for systemd user units in every directory systemd loads them from.

**Why** A cache_file setting equal to TokenGauge's old temporary path is its default, as TokenGauge itself treats it, so reading the setting literally looked in the wrong place. A unit masked or overridden in another directory must not be reported as enabled.

**Where** `src/paths.rs#tokengauge_snapshot` `src/paths.rs#cache_file` `src/paths.rs#systemd_user_units` `src/paths.rs#unit_dirs`

**Tests** `src/paths.rs#tokengauge_cache_file_is_read_like_tokengauge_reads_it` `src/paths.rs#user_units_are_searched_where_systemd_loads_them`

**Evidence** Commit 8e54c1c on 2026-09-29 ('read TokenGauge's snapshot where and how TokenGauge writes it'). Commit 8c08437 the same day: a masked or dangling timer is not reported as enabled.

**Revisit** If TokenGauge publishes its snapshot location through an interface.
