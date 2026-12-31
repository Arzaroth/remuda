# The local page

`remuda serve` opens a page with a sidebar of places and one page for each,
picked by the address's hash (`#/`, `#/cli/<id>`, `#/cli/<id>/automation`,
`#/usage`, `#/usage/requests`, `#/quota`, `#/quota/<id>`, `#/routing`, `#/proxy`, `#/remote`, `#/status`; `hash.ts`), so the
browser's back button and a
bookmark work. The token, which also travels in the hash, is read only from
a hash that does not start with `#/`.

Pages and sign-in notices share the available width up to 2160 pixels.
Overview groups providers with usage under CLI usage, links to Quota,
and keeps providers without readings in compact rows. Changing a provider's
weighting leaves the other meters and daily charts in place.

The sidebar opens with Overview, then groups its places under headings, each
a labelled group for a screen reader. **CLIs** has one link per CLI in use, or per CLI
remuda knows while none is, with
its icon, the login in use (or "signed out"), the share used of that login's
own window closest to full (a model's own limit only when it has no other)
over a small meter, the figure its card shows, and an "auto" tag when auto mode
is on. **Figures** has Usage and Quota. **Access** has [Routing](routing.md), the
API proxy and [Remote access](#remote-access), the last two with an on/off dot. **System** has Log; Status, with a dot that
turns amber when a vital is a warning and red when one is bad (`healthTone`,
[doctor.md](doctor.md)); and Versions, with a blue dot while remuda or TokenGauge
has a newer release (`updates.ts`: the sidebar asks `/api/versions` when the
page opens and every 30 minutes, answered from the server's 15-minute cache
of GitHub's reply, and the Versions view sets it from every check and update
it makes). Its foot holds Add a login,
the theme switch and the look switch. Refresh tokens is on Status.
Every view shows a Sign in action when a login needs attention or expires
within seven days ([warning tests](../../web/src/signin.test.ts)). In a window
up to 1040 px high the entries sit closer together. On a narrow
screen the sidebar becomes a bar
along the top with the logo, the page's name and a menu button, which opens
every place as a panel of tiles under it, in the same groups and order, with
the foot below them. Picking a place, tapping outside or
Escape closes it. Each CLI is shown by its own logo, in its own colour, both shared with
TokenGauge through Inferfolio (`icons.ts`), in the sidebar, the page heads, the overview, the proxy and
Add a login.

- **Overview** opens with four figures for the last 7, 30 or 90 days, today
  included: spend, tokens, the share of input tokens read from cache and
  requests through the API proxy (`Glance.tsx`). Each figure links to its Usage tab with
  the range and measure selected. The trend below it has a dotted segment
  for today. A missing value leaves a gap in both the line and its shading
  (`Charts.tsx`, `scale.ts`). Its change is over full days only: those of the range,
  without today, against the same days one range earlier (`compare.ts`), as a
  percentage, or in points for the cache share. The page writes both periods
  out. It says so instead of giving a change when the earlier days are not all
  on record, held no use or, for spend, when some use has no price. TokenGauge
  says where its record starts. The proxy's log does not, so an entry older
  than the earlier period has to prove it. A missing TokenGauge, an empty range
  and a proxy that is off are named as such. The row asks again every five
  minutes while the page is visible.
- Between the figures and the tiles, a panel plays back requests through the
  API proxy (`Live.tsx`, `traffic.ts`). It joins the keys, models and logins of
  the last 15 minutes by the ways tries took. A light travels each new
  request's tries in turn, comes back with a mark for how each went, and lights
  each stop it reaches. A refused try is followed by the next target the proxy
  picked, as the feed tells it ([proxy.md](proxy.md#what-the-page-watches)).
  A try is recorded once it has ended, so a light is a replay and the page says
  so, as it says that a CLI talking to its provider is not here. At most six
  requests are drawn at once, with the last two tries of each, and no try
  sets out over six seconds after it ended. The others are
  counted and never queued. A page that was hidden, folded, reconnecting or
  just opened draws nothing of what it missed. A column shows up to six stops,
  the most used, with logins at rest first, and one for the others. A login
  is known by its account and its name, since a name can pass to another
  account. It shows its window closest to full, and while at rest the model it rests for
  and the time left. Counts and the last two requests are written out, which
  is also what a screen reader gets. Hover over either request to trace
  its attempts across the map. Click it or press Enter to keep the route
  highlighted until you select it again, press Escape, fold the map or
  the request leaves the list. Tracing works with reduced motion and sends
  no request. Under 520 pixels of width the last three
  requests take the place of the map, and under reduced motion no light moves.
  With the proxy off the panel takes no room, and without recent requests it is
  one line. The fold is kept in `localStorage`.
- Under it is one tile per CLI, headed by its logo, with a combined meter: one usage window
  added up over every stored login TokenGauge has figures for, over a bar
  with a segment per login in its own tone, the soonest of their resets,
  and the login in use. A login with no figures for the window (skipped,
  failed, or a CLI's live login that is not stored) is left out.
  Weighted, the default wherever TokenGauge reports a `planWeight`, adds
  the logins up as TokenGauge's combined header does: each counts by its
  plan's nominal multiplier, in units of the largest plan, so an Ultra at
  31% and a Pro at 100% make "41% of 110%"; each segment is as wide as its
  weight, but never under a tenth of the bar, so a few small plans beside a
  large one stay readable (TokenGauge's split bar does the same), and a
  login with no known weight is left out and named. A window no login with
  a weight reports is counted once per login instead. The figures are
  rounded half to even, as TokenGauge prints them: the server adds them up
  with `inferfolio::plans`, TokenGauge's own code, and sends both sums
  (`shown` in the state), so the switch needs no round trip.
  Absolute counts every login once ("131% of 200%"). The switch shows only
  where there are weights, also on the CLI's Quota card, and the choice is
  kept per CLI in `localStorage` (`Weighting` in `Strip.tsx`). The tile shows the window with the highest share
  used until Show, beside one of the other windows listed under it with
  their totals, picks another (5 hours, Weekly, a model-scoped limit, ...);
  the pick is kept per CLI in the browser's `localStorage`. Each tile links
  to its CLI's page.
- A CLI with no stored login whose own login is signed out gets no tile,
  link or page (`windows.ts` `inUse`); Add a login still offers it. One signed
  into a login remuda has not stored stays, to import it. With no CLI in use
  at all, every one is shown.
- **A CLI's page** opens with its logo, the login in use and how many are
  stored, and, on the Logins tab, an "Auto mode on/off" badge that leads to
  its Automation tab.
  It has two tabs. Logins shows the CLI's tile, then its logins as a list
  that can be ordered as stored, by most headroom or by name (kept in
  `localStorage`). Find a login matches the name, label, email or plan when
  there are several logins. Hiding a row leaves its open editor intact.
  When the list has less than 824px for a row, the meters move below the
  name so Use and the details button stay in view (`styles.css`, `.login-main`).
  Sorting and priority changes move the affected rows in place unless the
  browser requests reduced motion. Automation holds the CLI's auto mode and keep-warm
  settings (below); its tab says "unsaved" while edits wait for Save.
- **One row per stored login**: a state dot, the name, label and email,
  the plan and state pills (the plan is TokenGauge's when the credential
  file does not say, as for Grok; "Kept warm" when keep-warm picks it), one
  small meter per usage window, how long its access token has left, Use (or
  "In use" on the one in use, which also has a green edge), and a chevron
  that opens its details in place: a row per usage window (its title,
  percentage and reset over a bar; then "Figures from N minutes ago" when
  TokenGauge carried them from an earlier ask than its snapshot, `windows.ts`
  `carriedSince`), a Claude login's banked usage-limit resets and when they
  expire, one row per kind as claude.ai lists them (`1 Fable reset`, `1
  weekly reset`, `banked.ts` `bankedRows`; resets of a kind this page cannot
  name get one row of their own with no button, and a count TokenGauge does
  not split, or splits into more than it holds, one plain row), each with a button
  saying what it resets and spending a grant of that kind (Reset Fable limit,
  Reset weekly limits; a Fable reset's tooltip names the 5-hour limit too when
  its `clears` lists `five_hour`, as on a Team Premium seat), greyed out with
  claude.ai's "There's no Fable usage to reset right now" while the kind is
  `idle`; spending from one row holds only that row until TokenGauge reports
  again, and its confirm names the kind; a button
  asks for a second click before it
  spends one and then holds until TokenGauge reports the new count, how long
  its access token and its sign-in (refresh token) have left, its
  keep-warm line, and Refresh, Sign in, Label, Rename and Remove.
  Sign in opens the Add a login dialog set to that login, with no CLI
  or name to pick. It closes once stored. OAuth renewals need no overwrite
  confirmation. Replacing an API key requires confirmation. The button
  stands out when the sign-in has run out. Remove asks
  for a second click; Use, Refresh and Remove are disabled on the active one.
  Sign in also updates a confirmed active login for the same account. The active one
  has Sign out too, for every CLI but the API-key ones (the state's
  `providers[].signsOut`), which asks for a second click and leaves the CLI
  with no login ([switching.md](switching.md#signing-out)).
  Use asks for a second click too when switching would drop the CLI's live
  login, naming what goes: "Drop alice@example.com unsaved?" for one not
  stored, "Drop the API key?", or "Lose work's newest tokens?" for one that
  could not be confirmed. It then switches with `discard`, as
  `remuda use --discard`.
  Label and Rename turn the label or the name into an input in its place,
  filled with the current value and sized to the text so nothing moves: the
  check button beside it or Enter saves, and the same button or Escape
  cancels, asking for a second click ("Discard?") when the value was changed.
  An open editor, and what was typed in it, survives the list being
  redrawn after another action.
- **Routing** shows counts from the draft. Jump to account groups,
  policies, project rules or the launch preview. The API aliases tab links
  to its aliases and scoped key form. The jumps are disabled while Save
  or Revert makes the forms unavailable. See [routing.md](routing.md).
- **API proxy** ([proxy.md](proxy.md)) separates network controls and
  routed models from client setup. It shows an on/off switch and whether it
  listens, an OpenAI / Claude / Gemini switch that shows that protocol's base URL with
  a copy button, the access key masked with show and copy buttons (a picker
  when there are several), the two shell `export` lines that protocol's
  clients read (`OPENAI_BASE_URL` and `OPENAI_API_KEY`,
  `ANTHROPIC_BASE_URL` and `ANTHROPIC_API_KEY`, or
  `GOOGLE_GEMINI_BASE_URL` and `GEMINI_API_KEY`) with one copy button, the
  key masked until shown but always copied whole, Manage keys to make and remove keys (a second
  click removes) and change the port, and the models it routes per CLI with
  the formats its endpoint speaks. The protocol last picked is remembered.
  Gemini uses the root URL. The page warns when Gemini CLI needs HTTPS
  on the LAN ([tests](../../web/src/proxy.test.ts)).
- **Log** groups events by day and combines search with CLI, event type
  and failures-only filters. See [log.md](log.md).
- **Status**: the vitals `remuda doctor` checks ([doctor.md](doctor.md)),
  with counts and proportions by level. Selecting a level filters only the
  local checks. Watched machines remain visible. Each row has a level label,
  its fix and, behind a toggle, its
  items (what the last refresh skipped or failed on, TokenGauge's errors, the
  logins to sign in again); and the store's path.
- **Versions**: a card each for remuda and TokenGauge with the version
  installed (TokenGauge's from `tokengauge --version`) and GitHub's latest
  release, and an Update button, unless a package manager owns the binary
  (selvedge's owner check for remuda, a path under `/usr` outside
  `/usr/local` for TokenGauge), which the card then says instead; a
  TokenGauge not installed gets a link to its repository, and one that does
  not answer `--version` is shown as not answering, with no Update. Below, the release
  notes of every release newer than the one installed, up to ten, or of the
  latest when none is, for the tool picked: the CHANGELOG section GitHub's
  release carries, its `###` headings as labels, up to the first `##`
  (GitHub's generated list of pull requests), with bold, code and `http(s)`
  links rendered and anything else as text (`notes.ts`). Each tool has a
  direct button to its notes. The first release starts open and the others
  expand individually. GitHub is asked
  when the page opens, at most every 15 minutes, and on Check for updates.
  Updating remuda is selvedge's `apply`, as `remuda --update`, then `remuda
  sync-units` a second after the answer; under the service that restarts
  the page, which keeps its token
  ([architecture/web.md](../architecture/web.md#restarting-on-an-update)),
  and the page reloads once it answers again. Updating TokenGauge runs
  `tokengauge --update`, which refreshes its own frontends.

The theme follows the system until the Auto / Light / Dark switch overrides
it. The page has three looks (`looks.ts`), picked beside the theme switch: Sage,
the default, green on a pale ground with condensed Archivo figures; Instrument,
a navy sidebar beside white panels with blue meters, amber buttons and
Schibsted Grotesk; and Slate, untinted greys with the page on one rounded panel
beside the sidebar, cards marked off by hairlines, and Archivo at its normal
width with figures that line up. Slate keeps colour for status, quota levels,
provider marks, chart series, the focus ring and the primary action. A look
changes tokens and surfaces in `styles.css`, never what a screen contains or
how its charts are drawn
([DEC-20261224-97caf4](../decisions/DEC-20261224-97caf4-three-looks.md)).
Both choices are kept in `localStorage` (`remuda-theme`, `remuda-skin`) and
applied in `<head>`, before the page draws. A stored look the page does not
know falls back to Sage.

When a CLI's live login is not stored, an Import box sits above its logins.
Enter in any of the page's inputs confirms it: the Import name, the pasted
sign-in code, the Add a login name and the in-place editors.
Import, and Sign in under Add a login, ask "Overwrite <name> (<email>)?"
when the name is taken, and replace it with `force` on the second click, as
`--force` does. Every confirmation holds only for the provider and name it
named (editing the name asks again), lasts 4 seconds, and ignores a second
click within 400 ms, so a double-click only arms it.
"Refresh tokens" refreshes every inactive credential due within the hour.

Add a login opens a dialog that picks a CLI by its logo, preselecting the
page's, and a name, and starts a sign-in. A sign-in with `fields` draws each
under the box for the code ([signin.ts](../../web/src/signin.ts)): a choice
as a select on its default (MiniMax's region), or on the region the login
was stored with when it is signed in again, and free text as an optional
secret input that always starts empty (OpenRouter's management key). Nothing opens by itself: the dialog
shows the provider's link, with Copy the link, and Open in, which asks the
server to open it where `[login]` says, as `login` does on Enter (see
[sign-in.md](sign-in.md); `POST /api/login/open`). When the server has no
display (`Choice::displayed`, which takes a service's from the desktop
session, see [sign-in.md](sign-in.md#where-it-opens)) or runs with
`--no-browser`, a new tab of the page's own browser would carry the session
a private window or the login's profile keeps apart, so Open is there only
when `[login] window` is `normal`; otherwise the dialog says to open the link
in a private window by hand (`opening` in
[signin.ts](../../web/src/signin.ts)). Either serves a page viewed through
a tunnel from another machine. When the server tried and could not open it,
Open says so, and with a normal window tries the tab too, which the browser
may block since it follows the server's answer rather than the click. Two selects above the box set where sign-ins open, the browser (the
desktop's default or one installed) and the window (private, the login's own
profile, normal), saved to `[login]` (`GET`/`POST /api/login/settings`); for
Claude and Codex, a checkbox saves `paste`. The box says whether any browser
will do or only one on the machine remuda runs on, which it names by hostname
(`localOnly`: Claude and Codex unless `paste`; `machine`), and shows Codex's
device code (`userCode`) to type in. Then Claude shows a box for the pasted
code when pasting, and otherwise waits for its callback, as Codex does for its
callback or its device code.
Cancel, or closing the dialog, abandons it, and frees the port a callback
sign-in listens on immediately: Codex's 1455, or Claude's.

Usage figures come from TokenGauge's snapshot, which remuda reads and never
writes. A refresh or a switch made from the page asks TokenGauge's daemon to
fetch at once, so a login it skipped as expired shows its figures within
seconds rather than at TokenGauge's next poll. Since TokenGauge 0.37 (its ADR 0003), its payloads and
errors name the stored credential they belong to, so each row shows its own
login's figures, or its own error, and the tile the active one's. A login
TokenGauge skipped because its access token expired, it is unverified or its
account has no plan says so. An older snapshot names no credential and holds the
login TokenGauge last saw for each CLI: then only the active credential shows
usage, the others say so, and until TokenGauge has fetched again after a
switch the new login says it is waiting rather than showing the previous
account's figures. A stale snapshot shows TokenGauge's reason, and a failed
fetch its error. Without TokenGauge, the page points to it and shows
everything else.
The page follows the store and TokenGauge's snapshot: a switch, import,
label or refresh made from the CLI or another page, a run of the refresh
timer, or a new TokenGauge fetch shows within a couple of seconds, without a
reload, in every open tab. A change to a CLI's own login, such as signing in
from the CLI, or enabling the refresh timer shows within a minute.

`remuda open` opens the page a running `serve` shows, and
`install.sh --serve` keeps one running as a user service. How the page is
guarded, the API it calls and the service are in
[architecture/web.md](../architecture/web.md).

## Usage

Three tabs, each filtered by a CLI and a login, the first two by a range (7,
30 or 90 days, 12 months), and the second by a proxy key.

- **Spend** is TokenGauge's `tokengauge --usage-json` (TokenGauge 0.52 or
  later), which `serve` runs on demand (`usage::spend`: found on `PATH` or in
  `~/.local/bin`, 10 seconds at most, one answer kept a minute): spend,
  tokens, output tokens and sessions, of which one is picked to drive the
  daily chart and breakdown. The chart starts with CLI lines and can
  switch to stacked bars. Model, CLI and login group the chart and table
  independently. The table also groups by day, most recent first. Sessions
  support CLI and day because the export does not say how to divide a
  session across models or logins. The first six entries by spend have a
  colour each and the rest form one series (`insight.ts`). Hover or focus
  a legend entry to highlight its series and matching rows when the table
  uses the same grouping. Moving the pointer away restores keyboard focus.
  Hiding a series removes it from the chart and scale. The full totals
  and table still include it. Show all lists the hidden amount. Tokens and cost by kind (new input, cache write, cache read,
  output) have their own card, and a model its own view. The figure and the
  split are kept in `localStorage` (`usageView.ts`). remuda prices nothing: every dollar is TokenGauge's, at
  each month's prices, so the page and the panel agree. A row TokenGauge has
  no price for counts its tokens and shows as unpriced, never as free (a total
  with some marks `+`). Logins come back as account digests and are named from
  the store's sidecars; a removed login keeps the last name the attribution
  ledger wrote down for it, marked "(removed)", and one the ledger never named
  is "A login no longer stored". Spend from before remuda recorded who spent it is
  unattributed ([switching.md](switching.md#whose-spend-it-is)). Without a
  TokenGauge that exports, the tab says why.
- **Proxy requests** is the proxy's request log
  ([proxy.md](proxy.md#the-request-log)), summed by the server per quarter hour,
  provider, model, login, key and outcome, and again by the page for each
  view: requests, output tokens per second while answers were written,
  tokens, the success rate (canceled requests aside), cache hit, latency,
  requests per minute, tokens per day per model, outcomes and the models that
  failed most, requests per day by outcome, and the split by login.
  The browser requests one extra day to cover time zone differences
  and filters the log to the chart's local dates before computing
  totals, filters and series (`requestWindow`).
  Select Requests for daily outcomes or Tokens for daily model usage.
  Selecting a legend row isolates that series while the totals keep
  all requests for the current filters, including cancellations.
- **Value** is what a week of each login bought: the API dollars it spent per
  percent of its weekly allowance, week by week, with a chart of the whole,
  priced closed weeks that saw use once there are two and how the last such
  week compares with the four before it (a week at 0% has no figure per
  percent). `value::weeks` joins TokenGauge's window history (its fleet
  view when fleet sync keeps one; the
  weeks it recorded as they closed, TokenGauge 0.56 or later, and the one
  still open) with the spend export of the last 400 days by login. A login's
  all-model week is its first weekly window of the three fixed ones at the
  time. **Fable only** pairs Claude's `claude-weekly-scoped-fable` window
  (older title `Fable only`) with `claude-fable` and `claude-fable-*` spend.
  This series has its own comparisons and never sets plan weights. A login
  whose weekly window moved to another slot keeps the weeks that ended before
  the move, and the week the move cut through is not counted, since its
  percent covers the whole of it. A week is matched to the spend by the account
  TokenGauge recorded it for, so a name the store reused for another account
  keeps the old account's weeks as a history of their own, and by its name
  only when that account is unknown. The spend comes by the hour
  (`--usage-json --by-hour`, TokenGauge 0.62 or later), so a reset mid-day
  splits the day at the hour it happened; an hour (or a day, from an older
  TokenGauge or past its hourly retention) the week covers in part counts in
  proportion, the row still running as spent when the export was made, a
  week reset early ends where the next one opened and says after how many
  days, and the open week runs to now ("so far").
  Value merges duplicate full Claude weeks for the same known account,
  login and meter when their deadlines differ by at most two seconds.
  The latest observation sets the usage and whether the week is open.
  At the same instant, the higher reading and evidence of closure win.
  A later opening on that meter also closes the earlier period. See the
  [tie rules](../decisions/DEC-20261222-efe5f1-value-reading-ties.md).
  When a Claude week has no successor and the history file was written
  between its last reading and scheduled deadline, a closed record counts
  spend through that reading even after the deadline passes. A trail still
  open in the file counts through now or its deadline, whichever comes
  first. Without evidence of early closure, including when a later rewrite
  loses that timing evidence, the scheduled end stands. See the [closure
  rules](../decisions/DEC-20261222-bb6772-value-early-closure.md).
  Offer cuts use that same end, so an offer starting after the week
  closed cannot remove its rate.
  Value keeps an expired Claude trail only if the file's modification
  time shows it was written before the deadline. It shows the last
  observed usage and spend through the deadline. The incomplete week
  has no rate or model intervals, even when an offer splits it into two
  parts. It cannot set plan weights or the Last week comparison.
  Hiding incomplete weeks hides all its parts.
  Where one machine missed an in-place refill, readings from the next
  period cannot set the previous period's final percentage. The last
  recorded percentage survives even when detailed samples have expired.
  Value keeps plan observations from both devices in time order. For an
  in-place refill it moves observations after the recorded opening to the
  new period, including those before the first new sample. A later reset
  confirmation can move intervening observations back.
  See [plan history across devices](../decisions/DEC-20261223-c0c773-value-fleet-plans.md).
  Each card covers one provider, login and account, with one weekly table.
  Within it, comparisons, model estimates and charts cover consecutive runs
  of the same observed plan name and weight. When several runs are visible,
  each row names its plan and each estimate identifies its period. TokenGauge supplies dated `plans` on closed windows and
  trails. Older windows without those observations stay together under
  **Plan unrecorded**. A change within one week leaves spend and usage
  visible but gives no rate or model estimate. A reset can separate the
  periods. Filtering out a change never joins the two sides. Historical
  periods compare their own weeks. Only the newest period can supply
  measured weight. A recorded weight must agree with the current one
  when available. Without a recorded weight the comparison uses the
  current advertised weight.
  When a confirmed reset moves the opening of a week, backfilled plan
  observations before the reset belong to the previous week. Without
  a plan reading after a reset, the new week has no recorded plan.
  See [the decision](../decisions/DEC-20261220-536c78-value-plan-periods.md).
  For a confirmed reset from the page, Value uses the time in the local
  [reset history](log.md#reset-history) and any readings taken just before
  redemption. It adjusts
  the split TokenGauge observed or splits a trail itself if polling missed
  the drop. Older log events without grant details can only adjust an
  observed split. A coincident Fable split indicates a Fable reset.
  Refused attempts never split a week. A lower reading up to two seconds
  before confirmation can already reflect the reset if the recorded
  pre-reset percentage matches. Without a matching event, TokenGauge's
  opening time stands. If both meters drop at the same opening and first
  observation, Fable reaches zero and weekly use remains, Value counts
  from that weekly remainder. See the [matching rules and regression
  tests](../decisions/DEC-20261221-67ab78-value-window-reconciliation.md).
  A fully cleared meter starts at zero. A Fable reset leaves other models'
  weekly use on the meter. When the first weekly reading is nonzero, Value
  counts the change from that reading and reports the prorated spend before
  it separately as `excludedUsd` (listed from a cent). Its Used is that
  change, with the meter's own last reading (`meter`) under it. Without a retained reading
  it shows no weekly rate. A closed record's final percentage can restore
  the pre-refill reading but cannot serve as the first post-refill sample.
  If a confirmed reset lacks a percentage, Value takes the last reading
  in that period strictly before the reset. See [reset boundaries](../decisions/DEC-20261223-8012f5-value-reset-boundaries.md)
  and [incomplete weeks](../decisions/DEC-20261223-8281ea-value-incomplete-weeks.md).
  The history files themselves stay unchanged.
  A Claude week is also cut where a usage offer began or ended (`OFFERS`,
  `apply_offers`), since 1% buys more on one side than on the other. The meter
  and the plan run on across the cut, so the later part counts from the level it stood at,
  with the spend from the cut on. `offer` is the rate in force. Both parts carry
  `weekOpenedAt`, the whole week's opening, and `continues` marks one that ends
  at a cut and not at a reset. The 0% a week opens at counts as a reading.
  When the readings either side are missing or more than two points apart, the week stays whole, is marked `unsplit` and has no rate. TokenGauge
  drops a closed week's samples after eight weeks, so its parts become one
  `unsplit` week then. Weeks and parts inside an offer, and `unsplit` weeks, set no
  comparison, plan weight or model rate. Nothing is rescaled, so an account the
  offer left out still shows its true figures.
  Spend no record attributes is shown beside the week, a week
  with unpriced use of its login or from before the usage record starts is
  marked, and a week of a login neither the store nor the attribution ledger
  names has no figure. An unreadable window history says so rather than
  showing no weeks. A CLI with two logins or more priced this way also gets
  each one's plan weight measured beside the advertised one (`weights`): its
  dollars per percent over its last four whole closed weeks with use in that period, under
  1% of spend no login claims and none of it unpriced, against the largest
  plan's, in units of the largest plan as the Quota card counts them. With the
  largest plan unmeasured, or a login with no spend on record, nothing is
  measured, and a name that held two accounts shows it on the newer one's
  card only. A ×0.63 plan measured at ×0.71 gives more per percent than its
  weight says. Use the export cannot see (the web, the desktop apps, a
  machine without TokenGauge) makes a week look worth less than it was, and
  the tab says so. A Filters button folds the tab's filters (`value.ts`
  `arrange`, remembered in the browser): a period, a floor on the percent
  used, and hiding removed logins (on by default; a login whose account the
  store no longer holds counts, and so does one with no account when no
  stored login, not itself removed, has its provider and name), weeks with spend no login claims, the open
  week, weeks marked incomplete, weeks with no spend and weeks a reset cut
  short. The comparison above the histories orders accounts by latest week,
  best dollars per percent across all eligible shown weeks, or name.
  Each row plots those weeks (`value.ts` `ratedWeeks`) on a shared scale
  and marks total dollars divided by total quota used. A row with several
  visible plan periods shows the number of periods. An account with no
  eligible week says "No rate". Select a row to jump to its history and
  use the return link to compare again. The comparison with earlier weeks
  uses the visible weeks of its period. The measured weight still reads
  the whole period. Each eligible period reports missing model data separately.
  On narrow screens each week groups usage, spend and the rate below its
  dates, followed by any notes.
  A card says how many of its weeks are hidden, and a login left with none
  is named under the cards.
- **Claude model value** appears under **All models**. It estimates, for each exact model name, the
  percentage points of the shared week one API dollar uses, and its
  inverse. Within one login and account, the baseline is the model with the
  most matched spend among those rated above zero. The model table fits
  the weeks shown after filtering, separately for each plan period.
  It reads TokenGauge's existing readings and hourly export,
  so no request goes to Claude, and it reaches back about five weeks, since
  TokenGauge rolls hours into days after 35 days. The five-hour and
  model-specific windows stay out.
  - `value::intervals` uses only the recorded account digest, within the
    export's coverage and before a cap or a drop. It uses each side of
    a confirmed reset separately and skips hours that cross it. An hour boundary needs a
    reading on it or equal readings either side. An uncertain boundary
    joins adjacent hours. A flat interval with spend counts. Unclaimed,
    unpriced or daily usage rules out the interval it touches, and an hour
    the login spent nothing in is left out. Weeks without usable samples
    still show their ordinary totals.
  - Matched hours stop at `value::matched_until`. The export adds up every
    machine TokenGauge syncs and holds each one's spend only up to its last
    report, which its `devices` give (`reportedAt`, TokenGauge 0.65 or
    later; without them nothing stops). The least recent report among the
    devices heard from within a week is the end: a machine silent longer
    is taken to be switched off, or a retired one would end them for good.
    The answer carries it as `matchedUntil`, and a login whose weeks reach
    past it by an hour says which hours wait (`waiting`). A report is not a
    heartbeat: a peer publishes only when its data changes, so the hours
    after an idle machine's last change wait until it changes again.
  - `modelRates` fits the changes in weekly use against dollars by model
    with no intercept, weighting each interval's points per dollar by
    spend. A model whose matched spend is worth under two points at the
    pooled rate stays out of the fit, since a column's size does not limit
    what it takes from the others. For each model left, the fit removes
    what the other models explain first. A rate needs two matched
    intervals and enough spend of the model's own, after that removal, to
    be worth two points at the pooled rate, so a fixed mix cannot separate
    its models. A fitted rate below zero shows as zero.
  - Each rate has a standard error: the scatter of the fit once three
    intervals are spare, never less than what whole-percent readings allow
    (each is off by up to half a point, and neighbouring intervals share
    the reading between them) or than each interval's own miss does (hours
    of very different spend do not scatter alike, and the largest decide
    the rate). With fewer spare the
    row says "Early estimate"; when twice the error passes a quarter of
    the rate it shows that range as "Rough".
  - `drift` rates each week alone and compares one model across them. Two
    weeks with eight intervals to spare whose rates are a quarter apart and
    four of their joint errors apart were not on one scale, and the table
    warns with the widest such pair: a model rated in one does not compare
    with a model rated in the other. The warning names no cause.
  - What it cannot see: a changing workload, use TokenGauge did not record,
    and a plan or limit that changed between weeks, which reads as a
    difference between the models used in them unless a model is rated on
    both sides of the change. A machine that spends for over a week without
    reporting is trusted to be off.

Usage charts are inline SVG (`Charts.tsx`). Hover or tap to inspect a date,
or Tab to the chart and use the arrow keys, Home and End. Moving the mouse
away restores the keyboard selection or the last tapped date. Only a
completed tap replaces a pin. On both Usage and Quota, the first finger
controls the reading until it lifts or the gesture is cancelled. A second
finger cannot move or pin the reading. Cancellation preserves the last pin.
The date stays pinned across midnight and range changes until it leaves
the visible range
(`inspection.ts` `createInspection`, tested in `inspection.test.ts`).
Escape dismisses Usage and Quota readouts even when focus is elsewhere
(`Charts.tsx` `onChartDismiss`). A stack shows the sum of the visible
series for that day.
Hiding a series changes that sum while the figures above still include it.
Usage, model detail and Value share the line and bar controls. Quota uses
the same line renderer with steps for recorded limits and dashes for
projections. On entry the chart draws from left to right. A refresh
retains series by ID and moves changed points. Daily and weekly trends
match overlapping dates when a new sample shifts the range. An interrupted
transition resumes from the visible points. If an outgoing date is
still collapsing, the new reading appears immediately. Overview
and table sparklines use the same updates. Reduced motion skips both
the initial draw and the movement.
Models and token rates take a fixed categorical palette (`--c1` to `--c7`, validated for both
themes), CLIs their brand colour, outcomes the status colours, each with a
legend or labelled values.

## Planned resets

In Quota, Plan a reset schedules an announced refill in browser local time.
The form lists CLIs in use and labels each field above its control.
If a selected CLI disappears, the form requires a fresh choice before
saving, even if the same CLI returns.
The form rejects times skipped by a clock change. The Usual pace estimate
looks at most fourteen days ahead. When several logins refill together,
the Next reset label describes the login displayed.
The CLI accepts `remuda reset plan codex --at "2026-12-26 16:00 PST"`,
`reset list` and `reset cancel ID`. The same store-locked handler serves
`POST /api/planned-resets` with action plan or cancel. The list comes from
`/api/state`. Login names and durations are optional. A duration covers every
window of that length, including scoped windows.

Each window keeps its real deadline and a sorted list of matching plans.
A plan before the deadline replaces that deadline in the projection only.
A later plan remains queued through a regular refill. The model opens a
fresh window on first spend. The chart, per-login forecasts and balanced
scores use these dates. Value, recorded burn, keep-warm and availability
use only observed data. A past plan waits up to one hour for an opening
at or after its time. A short window can still confirm a reset after it
closes if the snapshot retains its opening or deadline. This is evaluated
per login and window. An unnamed
reading from before the last switch cannot confirm the active login's
reset or hide the cancellation control. See the
[store contract](../decisions/DEC-20261226-017c90-planned-resets.md).

## Quota

Every login of a CLI pooled into one allowance, a card per CLI (or the one
picked by its chip), for the window shown: the longest one the logins report
unless the card's picker chose another. The logins add up as the overview's
tile does, weighted or absolute by the same switch (which the card repeats), in units of the largest
plan (`quota.ts`). The card says what is left of how much ("85% of 161%"),
what a usual week needs of it, when the pool runs dry or that it does not over
the projection, the first login to run dry and when, the next reset with what
it gives back and whose it is, and the burn. The dial shows the fraction
of the full pool left, even when the pool has more than 100 points.
Inspect the forecast with a pointer, touch or the keyboard. Arrow keys
stop at the edges, local hours, the snapshot and exact refills
(`quota.ts` `inspectionTimes`). Hovering temporarily adds the exact pointer
time to those stops. An arrow key moves to the adjacent stop. Moving the
mouse away restores the keyboard selection or the tapped time. A pin
expires when it leaves the forecast window (`inspectionRange` and
`createInspection`, tested in `quota.test.ts` and `inspection.test.ts`).
The readout distinguishes recorded and
projected values, includes the dotted pace when available and marks gaps
as missing data. Escape dismisses it.

- **Recorded** includes the closed samples TokenGauge retained before
  each current trail ([architecture/web.md](../architecture/web.md)).
  Newer windows take precedence from their first sample. A login without
  a current trail still starts with the snapshot. The pool starts when
  every login has a reading. A drop in usage marks a refill, and burn
  ignores any rise across a window boundary. The range goes back two
  weeks before the default. See [the history decision](../decisions/DEC-20261228-b843b3-quota-and-value-history.md).
- **Burn** is what the logins' figures rose by over the last 1, 3 or 6 hours
  (no less than a quarter hour on record), a fall from a reset not counted and
  a rise sampled across the start counted for the part inside it. The Usual
  week pace shows it over the last 3.
- **Usual week** (`usual`) is what the pool spends in each hour of the week
  (Monday 10:00, Sunday 15:00, in the page's time zone), averaged over every
  such hour on record: the current window's trail and the closed ones
  TokenGauge kept the samples of, eight weeks of them. A rise between two
  samples is spread over the time between them. An hour counts only when
  every login with a trail was on record through it, and not when every one
  of them sat full, since nothing could be spent then; while any login had
  room, switching to it spent the pool, so a capped login does not hide what
  was needed. An hour of the week never on record takes that hour's average
  over the other days. Its sum is the figure: what a usual week needs of the
  pool, with how many days it was learnt from; under a day on record there is
  none. A login with no hours on record is named beside the figure, since
  whatever it spent is missing from it. Hours follow the clock's, through
  daylight saving changes of an hour or half of one. Each login's own usual burn comes from every hour that login was on
  record, which can reach further back than the pool's, the ones it sat full
  left out. A window with no trail adds no hours, whatever its opening.
- **A usage offer** (`OFFERS` in `src/value.rs`) changes how much percent the
  same work costs. The server sends each provider's offers (`shown.offers`).
  The usual week is learnt at the usual rate, a rise during an offer counting
  for what it would have cost outside it, and every hour ahead spends at the
  rate in force then (`rateAt`, `steady`). The Usual week figure is at the usual
  rate, and says "outside the offer" while one runs. Every Claude login is taken
  to have the offer: nothing reports it, so one left out is learnt at twice its
  use for those days. A Last 1h, 3h or 6h burn
  is read the same way, so one measured across an end of the offer is at the rate
  in force after it. A projection changes rate at the offer's own minute, not at
  the next hour.
- **Pace** picks what the projection spends: Usual week (the default) spends
  each coming hour what that hour of a usual week does, flat through the
  nights and days off; Last 1h, 3h or 6h spend that burn around the clock.
- **Projected** spends the pace, times the Future usage pick (same, half,
  double, none), from now on, always from the login that resets soonest while
  it has any left; each reset fills its login back up, and a window that has
  not opened, or has just reset, opens when it is first spent from, so such a
  login is spent last. It is the best case the pool allows, since what a login
  has left at its reset is lost. With no pace on record the figures that need
  one say so, and the next reset is named without a gain, which would assume
  nothing more is spent before it. On Usual week the last 3 hours' pace is drawn beside it, dotted,
  for a day that is not going the usual way.
- **Drain rate** charts the burn instead, hour by hour over the record, and
  the pace ahead: hour by hour on Usual week, flat otherwise.
- **Each login** gets a row and remaining bar below the chart (`shares`): what it has left
  of its own window, its burn over the same hours in its own percent, and,
  weighted, that burn in the pool's units ("Of the pool"), so the rows add up
  to the card's burn and a login on a smaller plan shows its meter's real
  pace. On Usual week the burn is the login's usual burn, an average over the
  week from its own hours on record, so the rows need not add up to the
  pool's. It says when
  the login runs dry at that pace (spending its own usual hours on Usual
  week), or that its reset comes first or it is not burning, and when it
  resets. The projection's order
  does not change these: they are each login on its own.
- A window no login with a weight reports falls back to counting each login
  once even with the switch on Weighted; the card says "each login once here"
  beside the switch rather than flipping the CLI's saved choice.

The range is two weeks from three days before today, moved a week at a time.
The view, the pace, the future usage and each CLI's window are kept in
`localStorage` (`remuda-quota`).

## Auto mode

The editor numbers selected logins in priority order. A timed schedule shows
its hours on a 24-hour scale. Overnight ranges wrap around midnight.
`00:00-24:00` fills the whole band. Only the time input displays the end
as `00:00` ([schedule tests](../../web/src/config.test.ts)).

While auto mode is on, the Automation tab opens with what its last round decided
([auto-mode.md](auto-mode.md)): the rule in force, every login weighed with
its place, its window closest to its ceiling (and its score, with `balance`)
and why it was or was not picked, the decision and why, and the last
switch auto mode made. A switch the dwell holds back says so, and names the
login it would go to and why.

The Automation tab edits `config.toml`
([architecture/config.md](../architecture/config.md)). Auto mode's card has
its switch and two views, remembered per CLI in `localStorage`
(`remuda-auto-view`):

- **Simple**: every login in a list, in the order auto mode uses them
  (`logins`), each with a box to let auto mode pick it, arrows to move it, and
  one ceiling, written to both of its entries (`ceilings` and
  `long_ceilings`). A login in `logins` that is no longer stored shows as
  missing, and unticking it takes it out with its ceilings.
- **Advanced**: the same list with each login's own ceilings for the windows
  TokenGauge shows it has (one field for a login with one window, which takes
  `long_ceilings`), then the minimum time on a login, the CLI's ceiling,
  `balance` and its margin, the fallback and whether to take it even when
  maxed, and the rules, each with a schedule, its tiers and which logins it
  keeps for a schedule.

The card opens on Simple unless the config holds what only Advanced shows
(`advancedOnly`): a rule, a fallback, `balance`, or a login whose two
ceilings differ where both apply. Changing views keeps those settings and lists what
is still in effect. Reset advanced settings requires a second click in
Advanced. Only this action calls `simplify`, combining split ceilings.
Save or Revert still decides. The same editor appears under Routing's
Global auto mode tab.

Beside it, a card of the logins kept warm ([keep-warm.md](keep-warm.md)),
apart from auto mode since it runs whether auto mode is on or off, which
lists only logins with a 5-hour window (or no figures yet, or already
picked); and a card of schedules, whose days and hours are shared by every
CLI. A schedule a rule
uses cannot be removed, and renaming one renames it in every rule.

Edits stay on the page until Save, and are checked as they are made
(`/api/config/check`): what auto mode could not act on shows under the card
or rule it concerns, and Save waits until there is none. A page with no edits
follows the file when it is changed elsewhere; one with edits says the file
changed and offers to load it, dropping them, since saving over it is
refused.


## Proxy mesh

Open **Proxy mesh** on the local console. **Peers** lets a machine grant
incoming access, independently share route names, and pair or remove
destinations. **Routes** reorders destinations with a drag handle or arrow
buttons. Expand **+** to inspect the peer’s own order. Its choices apply
only to tools on that peer. The diagram tracks each moving destination
and respects reduced motion. Save the draft to change live priority.
If a refresh changes the displayed order during a drag, the editor cancels
the drag. Retrying a failed refresh keeps unsaved edits. A successful
refresh clears the read error and leaves any save error visible.
Only one refresh runs at a time. Replacing or removing a peer checks the
settings version from when the form or confirmation opened. Save another
destination before removing the only peer in a route.
The [simulator](../../web/src/mesh.ts) sends no traffic and uses hypothetical
logins. Like the [dispatcher](../../src/serve/mesh.rs), it attempts local
execution without a preflight check when this machine comes last.
See [the editor](../../web/src/components/Mesh.tsx), [simulation
tests](../../web/src/mesh.test.ts) and [proxy mesh](proxy.md#proxy-mesh).

## Remote access

The view turns the page's answers to other machines on or off
([how it works](../architecture/web.md#remote-access)). The switch
stays disabled until a password and a host name are set. It shows the addresses to open, each with a copy
button; for each address it listens on, what is wrong (not up yet, taken by
another program, closed by a firewall, with the command that opens it); the
password form and how many browsers are signed in; the host names; and the
machine's addresses grouped by interface, `0.0.0.0` last. **How devices
connect** offers a reverse proxy on the same machine or direct HTTP.
Selecting direct HTTP reveals the choices without opening an address.
Returning to the reverse proxy clears additional addresses. The page warns
that HTTP sends passwords in clear text unless the network encrypts them. A change that would cut off
the browser making it asks for a second click (`remote.ts` `cutsOff`).

Opened from another machine, the page first shows the host and a password form. The sidebar then has Sign out,
and Add a login says the sign-in ends with a code, for Claude and Codex, since
the browser is not on remuda's machine.

`remuda remote` prints the same settings. `remuda remote password` sets the
password, `remuda remote on --listen ADDRESS --name HOST` turns it on (both
repeatable, `--loopback-only` for a front end alone), and `remuda remote off` ends it.

## Watched machines

On the server's local API proxy card, **Proxy HTTPS** can generate a
certificate, replace one after confirmation or clear HTTPS and restrict
Remuda's listener to loopback. Clearing leaves reverse proxies and access keys
in place. A pending first setup shows which origin can recover LAN access.
The server checks the displayed configuration
before making changes. The page accepts a URL and never accepts private key
paths or material. Self-signed pairing details include the URL and fingerprint.
On the desktop, **Watch another machine** in Status takes these details
or a trusted URL plus a separately entered proxy key. Numeric loopback HTTP
shows a plaintext warning before submission. The desktop verifies
connectivity before saving. **Stop watching** confirms the displayed
registration and forgets the key on this desktop. These actions use
`/api/proxy/https`, `/api/watch/add` and `/api/watch/remove` locally.

Status on the local page shows the last successful contact, any error and
the most recent login states from `remuda watch` or the timer. Reading page
state performs no remote request. The service never returns saved watch keys.
Remote page sessions receive no watch data. Only local sessions can call
`/api/watch/login` and `/api/watch/login/finish`. [Status](../../web/src/components/Health.tsx)
shows the checked provider link and the code prompt or device instructions.
[Desktop sign-in](../../src/watch/login.rs) keeps the proxy key outside the page.
Before contacting a server, the desktop compares the displayed registration
with the [digest of the origin, key and optional pin](../../src/watch.rs).
Reload Status if any of them changes. Re-adding the same name with all three
unchanged leaves the registration valid. Status offers Sign in when the last
response included `canRelogin: true`.
Otherwise a warning directs the user to the server. See [the two-store
test](../../src/serve.rs) `watched_sign_in_from_status_renews_only_the_server_and_updates_the_desktop`.

## Remote sign-in permission

The API proxy card shows a switch for the currently selected key. Changing
the switch updates only that key and never starts a sign-in. The server
checks its current value before storing a login.

## Sources

- [Chart rendering](../../web/src/components/Charts.tsx), [geometry](../../web/src/plot.ts), [plot tests](../../web/src/plot.test.ts), [usage](../../web/src/components/Usage.tsx) and [breakdown tests](../../web/src/insight.test.ts)
- [Overview figures](../../web/src/components/Glance.tsx), [limits](../../web/src/components/Strip.tsx) and [remote settings tests](../../web/src/remote.test.ts)

- [Login search](../../web/src/components/Find.tsx), [row movement](../../web/src/motion.ts), [priority and schedules](../../web/src/components/AutoMode.tsx) and [config tests](../../web/src/config.test.ts)
- [Activity filters](../../web/src/log.ts) and [log tests](../../web/src/log.test.ts)
- [Diagnostic filters](../../web/src/components/Health.tsx), [level tests](../../web/src/vitals.test.ts), [release navigation](../../web/src/components/Versions.tsx) and [notes tests](../../web/src/notes.test.ts)

- [Certificate and watch controls](../../web/src/components/Pairing.tsx), [pairing details tests](../../web/src/proxy.test.ts) and [local session tests](../../src/serve.rs) `watched_logins_are_local_and_never_include_keys`

- [src/planned.rs](../../src/planned.rs), [CLI tests](../../tests/cli.rs) and [forecast tests](../../web/src/quota.test.ts)

- [web/src/components/Remote.tsx](../../web/src/components/Remote.tsx), [web/src/remote.ts](../../web/src/remote.ts),
  [web/src/components/SignIn.tsx](../../web/src/components/SignIn.tsx)
- [web/src/](../../web/src/), built by [build.rs](../../build.rs);
  the settings in [AutoMode.tsx](../../web/src/components/AutoMode.tsx) and
  [config.ts](../../web/src/config.ts)
- [src/serve.rs](../../src/serve.rs)
- [web/src/components/Sidebar.tsx](../../web/src/components/Sidebar.tsx), [web/src/looks.ts](../../web/src/looks.ts), [web/src/styles.css](../../web/src/styles.css), [web/serve.html](../../web/serve.html)
- [web/src/components/AddAccount.tsx](../../web/src/components/AddAccount.tsx), [web/src/signin.ts](../../web/src/signin.ts)
- [src/gauge.rs](../../src/gauge.rs)
- [web/src/quota.ts](../../web/src/quota.ts), [web/src/components/Quota.tsx](../../web/src/components/Quota.tsx)
- [src/runs.rs](../../src/runs.rs)
- [src/versions.rs](../../src/versions.rs), [web/src/components/Versions.tsx](../../web/src/components/Versions.tsx),
  [web/src/notes.ts](../../web/src/notes.ts)
- [src/value.rs](../../src/value.rs), [web/src/components/Value.tsx](../../web/src/components/Value.tsx), [web/src/value.ts](../../web/src/value.ts), [Value tests](../../web/src/value.test.ts)
- [src/usage.rs](../../src/usage.rs), [web/src/components/Usage.tsx](../../web/src/components/Usage.tsx),
  [Charts.tsx](../../web/src/components/Charts.tsx), [spend.ts](../../web/src/spend.ts),
  [requests.ts](../../web/src/requests.ts), [local date tests](../../web/src/requests.test.ts), [insight.ts](../../web/src/insight.ts),
  [usageView.ts](../../web/src/usageView.ts), [scale.ts](../../web/src/scale.ts), [insight tests](../../web/src/insight.test.ts)
- [web/src/components/Glance.tsx](../../web/src/components/Glance.tsx), [compare.ts](../../web/src/compare.ts), [compare tests](../../web/src/compare.test.ts)
- [web/src/components/Live.tsx](../../web/src/components/Live.tsx), [traffic.ts](../../web/src/traffic.ts), [traffic tests](../../web/src/traffic.test.ts)
- [Watch settings and reminders](../../src/watch.rs), [CLI tests](../../tests/cli.rs) and [page redaction test](../../src/serve.rs) `watched_logins_are_local_and_never_include_keys`
- [Remote sign-in](../../src/serve/relogin.rs), [key switch](../../web/src/components/Proxy.tsx) and [key and account tests](../../src/serve.rs) `proxy_relogin_requires_the_same_key_and_account`
