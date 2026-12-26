# Auto mode

remuda keeps each CLI on the most suitable of the logins the user allowed, and
moves it off one that is maxed. Each CLI is decided apart from the others. Its
settings are `[auto.<cli>]` sections of `config.toml`
([architecture/config.md](../architecture/config.md)), edited on the page or by
hand, and off by default.

## Who runs it

A thread in `remuda serve` (`serve::watch`). It runs a round when the store,
TokenGauge's snapshot or the config changes (looked at every 5 s), and at least
once a minute so a schedule takes effect on time. Auto mode works only while
`serve` runs; `remuda-serve.service` keeps it running.

A CLI whose auto mode is off is not looked at, so a round costs it nothing.
`remuda auto` prints, for every CLI the config sets up, on or off, what a round
would decide now and why, and switches nothing.

## A round

For each CLI whose auto mode is on (`App::auto_round`), under the store lock:

1. Sync the live login back (`ops::sync_live`). A live login remuda could not
   keep makes the round hold: one not stored, an API key or other login it
   cannot store, one it could not confirm, unreadable files.
2. Read the figures from TokenGauge's snapshot (`auto::figures`). It holds when
   there is no snapshot, none for this CLI, a snapshot over 30 minutes old (the
   daemon has likely stopped), or one older than the CLI's last switch (by hand
   or by auto mode): it waits for TokenGauge to fetch again. A snapshot from
   before TokenGauge stamped its time is as old as its file. A login whose figures carry an error, are stale or are missing
   cannot be picked this round, nor can one a `remuda run` session holds
   ([run.md](run.md)). A snapshot that names no credential (before
   TokenGauge 0.37) holds the active login's figures only, and so does one
   from before 0.70.0 for Antigravity.
3. Decide (`auto::decide`, below).
4. If the decision is a switch, switch as `remuda use` does, never
   discarding (`ops::switch_when`), then nudge TokenGauge. A CLI whose running
   sessions keep the old login (`Provider::sessions`: Codex) holds instead
   while one runs (`process::sessions_open`): Codex never takes up a new login
   while it runs, and a refresh it has in flight writes the old account's
   tokens into the new file. The check runs in the decision and again once the
   live login is locked, right before the write, so a session started during
   the switch's own sync and refresh is caught. A process counts by name, by a
   release binary named after its target (`codex-x86_64-...`), or as a
   `codex.js` script under node, bun or deno (on macOS from `proc_listallpids` and `KERN_PROCARGS2`, [macos.md](../architecture/macos.md#processes)); not being able to read `/proc`
   counts as a session running. A `remuda run` session's `codex`, which has
   `REMUDA_OUTER_CODEX_HOME` in its environment and a `CODEX_HOME` under
   `.runs`, does not count: it is on files of its own ([run.md](run.md)).

Each login the decision weighs carries a note: why it cannot be picked, or
its window closest to its ceiling (`weekly at 83%, full at 97%`).

What each CLI's round decided, and the last switch auto mode made, are kept in
memory and sent to the page with the state. The service's log gets a line for
each switch, each failed switch (once per error), and each change of decision
(its kind or target, not its reasons, whose figures move every round).

## The decision

1. **The rule in force** is the first whose schedule holds now; `otherwise`
   holds any time. A schedule's days are local, and a range that ends before
   it starts runs past midnight and belongs to the day it started. With no rule
   in force, the `logins` list is the only tier; with none set, the round holds.
2. **Reservations.** Outside its schedule, a reserved login is kept for it,
   unless its longest window resets before the schedule next starts: then its
   headroom would be lost anyway, so it gets a tier of its own ahead of the
   others and is spent first. Inside its schedule a reservation does nothing.
3. **Tiers.** Without `balance` (the default), every login of the list or of
   a tier is a tier of its own, in its place: the list is the order. The
   first tier holding a usable login wins. A login is usable
   when it has figures and none of its account's windows is full. A window is
   full at the CLI's `ceiling` (default 100%), or at the login's own entry,
   lower or higher than the CLI's: its `ceilings` one for the shortest of
   its windows when it has several (Claude's 5-hour one), its
   `long_ceilings` one for the others (Claude's weekly one) and for a
   login's only window: switching
   before the wall leaves room for TokenGauge's figures lagging behind real
   use. A
   model's or feature's own limit (TokenGauge's extra windows, such as Claude's
   "Fable only") does not count, unless the login has no other window, as
   Codex's monthly one. A window whose reset has passed since TokenGauge read
   it counts as empty.
4. **The score**, with `balance` only, within a tier: the headroom left in the login's longest
   window, up to its ceiling, divided by the hours until it resets (at least
   one). A [planned reset](web-page.md#planned-resets) can shorten that
   time for the matching login and duration. If the provider gives no
   deadline, the normal window length still bounds the score. A named
   plan follows an unnamed reading only for the confirmed active login
   when it has no named reading. Both the CLI and the daemon check the
   provider sample time, when available, as well as the snapshot time.
   A sample from before the last switch cannot carry the new login's plan.
   See the [score regression test](../../src/serve.rs).
   If plans cannot be read, balanced auto
   mode holds and balanced routing reports the error. The [CLI preview](../../src/commands.rs)
   still shows ordinary priority decisions and keep-warm status alongside
   each hold. See the [mixed-provider test](../../tests/cli.rs).
   A plan leaves tiers, reserved
   logins, ceilings and the rules for switching running sessions intact.
   A login close to
   its weekly reset with headroom left beats one whose week has just started.
5. **Against the active login.**
   - Already on the best pick: stay.
   - The active login is full, in the rule or not: switch now, whatever the
     dwell.
   - The active login has no figures: stay, rather than move blind.
   - The active login is not one the rule allows now: switch.
   - The best pick is in an earlier tier: switch.
   - Same tier: with `balance`, switch only when the best pick scores
     `margin` (default 25%) more; without, stay.
   - Any of these three switches waits until `dwell` (default 30 min) has
     passed since the last switch; meanwhile the decision stays and says
     which login it would go to and why.
   - No usable login at all: if the active login is full too, or none is
     signed in, go to the `fallback` login, unless it is at 100% on a window
     (with `fallback_when_maxed` it goes all the same, to spare the login
     it leaves), has no figures or is kept for a schedule now; otherwise
     stay, and switch once one resets.
   - Nothing signed in: switch to the best pick.

remuda cannot tell a session in the middle of a request, so a switch does not
wait for one. Claude Code takes up the new login on its next request.

## Sources

- [src/planned.rs](../../src/planned.rs) `forecast` and `only_observed_openings_confirm_a_planned_reset`

- [src/auto.rs](../../src/auto.rs)
- [src/serve.rs](../../src/serve.rs) `watch`, `App::auto_round`
- [src/commands.rs](../../src/commands.rs) `auto`
- [src/config.rs](../../src/config.rs)
- [crates/remuda-core/src/ops.rs](../../crates/remuda-core/src/ops.rs) `switch_when`
- [crates/remuda-core/src/codex.rs](../../crates/remuda-core/src/codex.rs) `sessions`
- [web/src/components/AutoMode.tsx](../../web/src/components/AutoMode.tsx)
