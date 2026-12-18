# DEC-20261218-42f6e6 Auto mode follows the list unless asked to balance

**Kind** Rule

**Status** active

**Who** The maintainer committed the change on branch feature/auto-simple (bc71255). The commits do not say who asked for it.

**When** 2026-11-06

**What** By default auto mode uses logins in the order the user put them: the first under its ceiling wins, and the CLI goes back to an earlier one once it has room. With `balance`, within a tier the score is the headroom left in the longest window per hour until it resets. A reserved login is freed outside its schedule when its window resets before the schedule starts, with or without `balance`.

**Why** A ranking the user cannot see coming overrode what they set up, so ranking is opt-in. Picking the login with the most headroom leaves another's week to expire unspent, so the score weighs headroom by time to reset.

**Where** `src/auto.rs#decide` `src/auto.rs#score` `web/src/components/AutoMode.tsx`

**Tests** `src/auto.rs#without_balance_the_list_order_wins_over_a_better_score` `src/auto.rs#without_balance_a_rule_tier_goes_in_its_order` `src/auto.rs#a_freed_reservation_is_spent_before_a_better_score` `src/auto.rs#at_night_a_reserved_login_whose_week_ends_first_is_spent_first`

**Evidence** Retired register entry of the same name, which replaced 'Auto mode spends first what a reset would wipe' (579a96d, 2026-10-21) in bc71255 on 2026-11-06.

**Revisit** If users report that list order wastes windows they expected balance to spend.
