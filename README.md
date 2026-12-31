<p align="center"><img src="assets/remuda.svg" width="112" alt=""></p>

# remuda

A remuda is the herd of spare horses a rider picks a fresh mount from each day,
while the rest recover. This one holds Claude Code, Codex, Grok, Kimi Code,
Cursor and Antigravity (`agy`) logins, and GLM, opencode Go, DeepSeek, MiniMax, OpenRouter and Copilot
API keys.

Keep several accounts per CLI and switch the one it uses, without logging out
and back in and without a separate `CLAUDE_CONFIG_DIR` or `CODEX_HOME`.
History, plans, settings and MCP server logins stay shared; only the account
changes.

```
$ remuda ls
Claude Code
* work (Job)  me@work.example  ultra     token in 5h, refresh in 29d
  perso       me@example.com   max       token in 2h, refresh in 12d

Codex
* main        me@example.com   plus      token in 9d

$ remuda use perso
switched Claude Code to perso (me@example.com)
```

## Install

Linux or macOS, x86_64 or aarch64:

```sh
curl -fsSL https://raw.githubusercontent.com/Arzaroth/remuda/master/scripts/install.sh | bash
```

This downloads the release archive for your architecture, checks it against
the release's `SHA256SUMS`, installs `remuda` into `~/.local/bin`, enables
`remuda-refresh.timer`, which keeps the inactive logins' tokens fresh every 30
minutes, and installs completions for bash, zsh and fish when it finds them.
Pass `--no-timer`, `--no-completions`, or `--version vX.Y.Z` to pin a release
(0.19.0 or later; `... | bash -s -- --no-timer`). `--serve` also enables
`remuda-serve.service`, which keeps [the page](#the-page) running for
`remuda open`. Afterwards, `remuda --update` replaces the binary
with the latest release and brings the systemd units you installed up to date.

If your shell sets `CLAUDE_CONFIG_DIR`, `CODEX_HOME` or `REMUDA_STORE`, the
installer copies them to `~/.config/environment.d/60-remuda.conf` so the timer
looks where you do. If you change `CLAUDE_CONFIG_DIR` or `CODEX_HOME` later,
the timer notices: it compares its view with where your last `remuda` command
found each CLI, and refuses to refresh one it would look for in the wrong
place, saying what to set in that file (`journalctl --user -u remuda-refresh`).

### macOS

The same `install.sh` installs the macOS archive. The refresh timer and, with
`--serve`, the page are LaunchAgents rather than systemd units:
`~/Library/LaunchAgents/com.github.arzaroth.remuda.refresh.plist` and
`com.github.arzaroth.remuda.serve.plist`, loaded into your login session
(`launchctl bootstrap gui/$(id -u)`), logging to `~/Library/Logs/remuda`. The
installer writes the directory variables your shell sets into the agents
instead of `environment.d`, and `remuda --update` rewrites and restarts them.
Loading them needs someone logged in to the Mac's desktop, even when you
install over SSH.

Claude Code and cursor-agent keep their logins in the login Keychain on a Mac,
and remuda switches them there ([How a switch works](#how-a-switch-works)).
Over SSH the Keychain is locked: run `security unlock-keychain` in that shell
first, or remuda refuses to touch a login the Keychain holds. Sign-ins over SSH
paste their code (`remuda login --paste`), and `remuda restore FILE --paste`
sets a Mac up from a Linux machine's `remuda export FILE` the same way.

### Packages

Each release has a `.deb`, an `.rpm` and an Arch package for x86_64 and
aarch64. They install the binary into `/usr/bin`, the completions, and the
units, which are yours to enable:

| Distribution | Install |
|---|---|
| Debian, Ubuntu | `sudo apt install ./remuda_X.Y.Z_amd64.deb` |
| Fedora, RHEL, openSUSE | `sudo dnf install ./remuda-X.Y.Z-1.x86_64.rpm` (`sudo zypper install` on openSUSE) |
| Arch | `sudo pacman -U ./remuda-bin-X.Y.Z-1-x86_64.pkg.tar.zst`, or `makepkg -si` from the PKGBUILDs in `remuda-vX.Y.Z-pkgbuild.tar.gz` (`remuda` builds from source, `remuda-bin` repackages the release) |

```sh
remuda ls                                         # records where each CLI keeps its login
systemctl --user enable --now remuda-refresh.timer
systemctl --user enable --now remuda-serve.service   # optional, for `remuda open`
```

A package does not write `environment.d` for you: if your shell sets
`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `REMUDA_STORE` or another CLI's directory,
put the same lines in `~/.config/environment.d/60-remuda.conf` before enabling
the timer. After a package upgrade, restart `remuda-serve.service` if it runs.

The `.rpm`s, the Arch packages (a `.sig` beside each) and `SHA256SUMS` (in
`SHA256SUMS.asc`) are signed with the release key
[`packaging/remuda.asc`](packaging/remuda.asc), fingerprint
`0630256DBF85D5A91C9ED7AD18B546E18A0C5512`. Trust it once:

```sh
curl -fsSL https://raw.githubusercontent.com/Arzaroth/remuda/master/packaging/remuda.asc -o remuda.asc
gpg --import remuda.asc && gpg --verify SHA256SUMS.asc SHA256SUMS   # any distribution
sudo rpm --import remuda.asc                                         # Fedora, openSUSE
sudo pacman-key --add remuda.asc && sudo pacman-key --lsign-key 0630256DBF85D5A91C9ED7AD18B546E18A0C5512  # Arch
```

The binary is static, so the packages run on anything from Debian 12 and
Ubuntu 22.04 up. A packaged binary upgrades through its package manager:
`remuda --update` refuses to replace it.

When moving from `install.sh` to a package, first remove any routing shims
with `~/.local/bin/remuda shims --remove`. Only the binary they point to can
remove them. Then remove `~/.local/bin/remuda` and
`~/.config/systemd/user/remuda-*`. Both take precedence over the package's
copies. After installation, run `remuda shims` with the package binary to
recreate the links if you used them before.

## Commands

A credential is addressed by its name when only one CLI has that name, and as
`<cli>/<name>` (`claude/work`, `grok/perso`) otherwise. Commands that create one
take `-p <cli>`: `claude` (the default), `antigravity`, `codex`, `copilot`,
`cursor`, `deepseek`, `glm`, `grok`, `kimi`, `minimax`, `opencode` or
`openrouter`.

| Command | Does |
| --- | --- |
| `remuda import <name> [-p <cli>] [--force]` | Store the current CLI login. Use `--force` to replace an existing name |
| `remuda login <name> [-p <cli>] [--force] [--no-browser] [--browser <id>] [--window private\|profile\|normal] [--paste\|--no-paste]` | Sign in through the browser. Reusing the name renews the same account and updates the CLI if active. Only an inactive login can be replaced with a different account using `--force`. Prints the link first; Enter opens it where `[login]` in config.toml says, unless `--no-browser` is given or there is no display (`DISPLAY` or `WAYLAND_DISPLAY`), when you open it yourself. Claude and Codex call back to this machine; `--paste` lets a browser elsewhere finish, with a code to paste (Claude) or a device code (Codex), the default over SSH or, on Linux, with no display, and `--no-paste` asks for the callback anyway |
| `remuda use <name>` | Make a stored credential the one its CLI uses |
| `remuda export [file] [--move <name>] [--without-s3-keys]` | Send this machine's logins and settings to another one, through wyrmyon or magic-wormhole, or sealed into a file under a passphrase |
| `remuda restore [file] [--force] [--no-sign-in] [--paste\|--no-paste]` | Set this machine up from what `export` sent, then sign in again the logins that cannot be copied |
| `remuda signout <cli>` | Sign the CLI out and keep its login in the store |
| `remuda run <name> [-- args]` | Start Claude Code, Codex or Grok on a stored login for this session only, without switching; `remuda claude <name>` is the same |
| `remuda route <cli> [path] [--repository host/owner/repo] [--login name]` | Explain a project decision without launching or refreshing |
| `remuda shims [--remove]` | Create or remove private Claude, Codex and Grok links and print their directory |
| `remuda pin [name] [--remove <cli>] [--allow]` | Pin a login to this directory in `.remuda.toml`, show the pins in force, or trust a `.remuda.toml` as it is |
| `remuda shell-init <shell>` | Print functions that start `claude`, `codex` and `grok` on the login pinned where they run |
| `remuda env <name>` | Print the `export` line that selects a stored API key in a shell |
| `remuda` | Show every stored login, the one each CLI uses (`●`), and when its credential file was last written |
| `remuda ls [--json]` | List stored credentials and mark active ones. Text warns up to seven days before sign-in expires. In JSON, check `refreshTokenExpiresAt` (Unix milliseconds, or `null` if unknown) for advance notice. `needsSignIn` becomes true on expiry or a recorded refresh refusal |
| `remuda refresh [name] [--force] [--within MIN]` | Refresh the inactive credentials expiring within `MIN` minutes (default 60), and active logins after `[refresh] active_after` minutes of expiry or repeated Codex usage rejection (default 15) |
| `remuda label <name> [text]` | Set the label shown beside a credential, or clear it |
| `remuda rename <name> <new>` | Rename a stored credential |
| `remuda rm <name>` | Delete a stored credential |
| `remuda reset plan PROVIDER --at TIME [--login NAME] [--window weekly/session/MINUTES]` | Forecast an announced reset |
| `remuda reset list` and `remuda reset cancel ID` | Show or cancel plans |
| `remuda auto` | Say which login auto mode would put each CLI on now, and why |
| `remuda log [name] [-n N] [--json]` | Show what remuda did: switches and who made them, refreshes, auto mode, keep-warm, the proxy |
| `remuda proxy-https --cert PATH --key PATH [--public-url URL]` | [Enable HTTPS on the proxy port](#https-for-the-proxy) |
| `remuda proxy-https --self-signed [--public-url URL]` | Create a certificate for desktop pairing. Use `--show` to see its fingerprint |
| `remuda watch add [url] [--name name] [--fingerprint SHA256]` | Check a proxy and remember its key on this machine |
| `remuda watch` | Check all watched machines and list their sign-ins |
| `remuda login --on <machine> <name>` | Renew the same account on a watched machine |
| `remuda watch remove <name>` | Forget a machine and its key |
| `remuda doctor [--json]` | Check what remuda relies on (the service, the refresh timer, TokenGauge, the logins, the CLIs' versions) and say how to fix what is wrong |
| `remuda serve [--port N] [--no-browser]` | Do all of the above from a page in the browser, and run auto mode |
| `remuda open [--no-browser] [--add]` | Open the page a running `serve` shows; `--add` opens it on the add-account sheet |
| `remuda remote [password\|on\|off]` | Show or change whether the page answers other machines, [with a password](#from-another-machine) |
| `remuda artifact` | [Manage Claude HTML pages](#claude-code-artifacts) without changing the active login |
| `remuda help skill` | Print a SKILL.md that tells Claude Code sessions how to live with remuda, with the artifact hook's settings |
| `remuda completions <shell>` | Print a completion script |
| `remuda --update` | Replace the binary with the latest release |
| `remuda --check-update` | Report whether a newer release exists |

`login` prints the provider's sign-in link first, so you choose the browser.
Enter opens it where `[login]` says (`--browser` and `--window` for one run):
by default a private window of your default browser, so the account you are
signed into there stays put. remuda knows how to open Brave, Chrome, Chromium,
Vivaldi, Edge, Opera, Helium, Ardia, Firefox, LibreWolf and Zen, not their Snap
or Flatpak packages; any other browser gets the link through `xdg-open`, in a normal window, where it
may already be signed in. Sign in with the account to add. Claude and Codex call back to remuda, so their
browser must be on this machine, and Codex's port 1455 must be free (not while
`codex login` runs); with `--paste`, Claude shows a `code#state` string to
paste back and Codex a device code to type in instead, from any machine's
browser. Over SSH (`SSH_CONNECTION` or `SSH_TTY` set), or on Linux with
neither `DISPLAY` nor `WAYLAND_DISPLAY`, both do so by default; `--no-paste`
asks for the callback anyway, as when port forwarding brings it back. Grok and
Kimi show a code to approve and Cursor a confirmation, and remuda waits for the
provider to say it is done, from any machine's browser. Antigravity shows a
code to paste back, also from any browser; `agy` must be installed, since it is
what signs in. The API key providers
open their key page and ask for the key; Copilot asks for a GitHub token
(`gh auth token` prints yours), MiniMax then for its region (`global` or
`cn`), and OpenRouter for an optional management key, which TokenGauge needs
to show the account balance.

## Monitor sign-ins on another machine

Standard HTTPS monitoring needs Remuda 0.56.0 or later on both machines.
For [self-signed HTTPS](#self-signed-https), use Remuda 0.57.0 or later
on both machines. Restart any running `remuda serve` after upgrading to
load the new page.
On a fresh desktop with no local logins, run `remuda watch` once to initialize
the private store, then `remuda open` if installed with `--serve` or
`remuda serve` otherwise.

On the desktop, open **Status → Watch another machine**, paste the pairing
details or a trusted HTTPS URL, enter the proxy key and choose **Check and watch**.
**Stop watching** forgets the key on this desktop. To revoke access for every
copy, remove the key on the server.

For the CLI, [set up HTTPS on the server's proxy](#https-for-the-proxy),
then add it on your desktop. Enter the Remuda proxy key when prompted.

```sh
remuda watch add https://proxy.example.com:8317 --name box
remuda watch
```

Without a URL, `remuda watch add` offers to reuse an Anthropic or OpenAI
base URL and matching Remuda key from the environment. The command checks
the connection before saving the key in the private local store. A
restricted key shows only the logins it can use. For a tunnel, you can
also use HTTP on a numeric loopback address. IPv6 addresses get a name
starting with `ipv6-`. Use `--name` to choose a shorter one.

Enable the refresh timer on your desktop to check watched machines every
30 minutes. Reminders follow the local sign-in schedule. A machine that has not
answered successfully for a day gets one alert until it recovers.
The local page's Status view shows the last results. You can leave
the page closed and run the timer without TokenGauge.

To renew a login from your desktop, enable **Remote sign-in** on the
server's proxy key. It starts off. Use **Sign in** on the local Status
page or run one of these commands with an existing login name.

```sh
remuda login --on box work
remuda login --on box -p codex work
```

Open the provider link and follow the prompt. Choose the same account.
The server keeps the new credentials. Remote sign-in cannot add a login,
replace it with a different account or take `--force`. If Remuda reports
that the login was saved but the active CLI update failed, close that CLI
on the server. Run `remuda doctor` there and check that the service can
write the CLI's login files before using the saved login again.

To stop monitoring a machine and delete its saved key from your desktop,
run `remuda watch remove box`. The key still works on the server.

Before downgrading a desktop to 0.56.0, use **Stop watching** or
`remuda watch remove <name>` for each machine paired with a fingerprint.
Even one pinned entry prevents 0.56.0 from reading the entire watch list.
You can keep watches that use standard HTTPS trust.

## Another machine

`remuda export` on this machine and `remuda restore` on the new one copy the
logins, `config.toml`, the proxy's settings and TokenGauge's
fleet. Proxy keys, certificate and key paths, the public URL and watched
machines stay local. The fleet includes S3 keys unless you pass
`--without-s3-keys`, so the new machine can join on its own. That needs TokenGauge on both machines,
with `--sync-export` on this one and `--sync-join` on the new one; when
TokenGauge or its fleet key is missing here, export says so and goes on
without the fleet. With wyrmyon or magic-wormhole installed,
export prints a code and restore asks for it; otherwise `remuda export
<file>` seals everything into a file in age's format, under a passphrase, and
`remuda restore <file>` opens it.

API keys, Cursor and Antigravity logins go across as they are. Claude Code, Codex, Grok and
Kimi logins do not: their refresh tokens are single use, so two machines
sharing one would sign each other out. restore signs each in again instead,
the way `remuda login` does (from a browser on any machine over SSH or, on
Linux, with no display, or with `--paste`), and stores it only if it is the
same account.
`--move <name>` carries a login's tokens anyway and drops it here, for a
machine you are retiring; its tokens are set aside here first, and it stays
when a refresh changed them while the bundle was on its way. restore keeps
the logins already here; `--force` replaces them, but never the one a CLI or
a `remuda run` session uses, nor one it cannot read, and never the proxy's
client keys (proxy settings it cannot read stay as they are). Tokens restore
could not store, and those a login here held when `--force` replaced it, go
to a set-aside file whose path it prints (an API key it keeps out is not set
aside, since the sending machine still has it; one it replaces is). A
login, config.toml or the proxy's settings it cannot write is reported and the
rest restored, the sign-ins included. A bundle received over a wormhole is
kept in the store for another try, as a `.received-<ms>.json` file whose path
restore prints, in two cases only. When restore stops on an error (what was
received is not a bundle it reads, or restoring fails, its lock on the store
not taken for one), it says where the bundle is kept, or that it is lost when
the store cannot hold it, then fails with that error. When tokens it carried
could be neither stored nor set aside, it fails after the sign-ins naming those
logins and where their tokens are: the kept bundle, or, if the store could not
hold it, the sending machine's store or set-aside file. Anything else keeps no
bundle, a config.toml or proxy settings it cannot write included; a file given
to `restore` stays as it is, and is where such tokens are. A login
of a provider the new machine's remuda does not know is skipped without being
set aside there, so keep the set-aside file `--move` printed here until that
login works over there.

## Keep work and personal accounts apart

Open **Routing** on the local page. Create a group of work accounts, allow
it in a policy, then map your work directory tree to that policy. Add a Git
namespace or exact repository for clones elsewhere. Preview a path before
saving. The first save turns routing on for `remuda run` and its shorthands.
By default unmatched launches are refused. With no saved rules, launches
keep their previous behavior.

```sh
remuda route claude ~/src/work/widget
remuda route codex --repository github.com/example/widget
remuda run codex -- -C ~/src/work/widget
```

All matching policies must permit the same account. A pin or explicit
login can narrow the choice. Renaming a login keeps its grant, replacing
it with a different account does not. New policies require fresh TokenGauge
figures. A policy can also use auto mode's schedules and ceilings without
enabling global switches. If every allowed login is full, the launch stops.

To intercept ordinary `claude` and `codex` commands, put the directory
printed by `remuda shims` first on PATH. Remove those links with
`remuda shims --remove`. Neither edits your shell or Omarchy dispatchers.
Once routing is configured, intercepted launches skip Omarchy's account
dispatcher so nested commands still reach the shim. Keep the real CLI on
PATH. Only intercepted launches are covered. Keep a directory rule for sensitive
work since repository remotes can change. Managed launches start a new
session and reject resume and known authentication overrides. When the
global login is selected, the session gets an isolated access token.
Close it and relaunch at expiry.

See [Routing](brain/features/routing.md) for exceptions, worktrees,
pin migration, supported options and the limits of isolation.

## A login per session, and per repository

`remuda run work` starts Claude Code on `work` without switching what every
other terminal uses; `remuda codex perso -- exec "..."` does the same for
Codex, and `remuda grok perso` for Grok. The session gets a
`CLAUDE_CONFIG_DIR` (or `CODEX_HOME`, or `GROK_HOME`) of its own under the store. Everything in your real one is linked into it, so history,
projects, settings and MCP servers stay shared. Only the files holding the
login are its own: for Claude Code, copies of `.credentials.json` and
`.claude.json` holding that login. A second terminal on the same login joins
the session. When the last one exits, the tokens the CLI refreshed go back to
the store once remuda has confirmed whose they are, and what else it changed
in those copies is merged back into yours. Offline, the session's directory
stays under the store, holding the login, until a later command can confirm
them. While it runs, that
login is left alone: not refreshed, switched to, removed or pinged.

Pin a login to a repository and every `claude` started there uses it:

```bash
cd ~/src/job && remuda pin claude/work      # writes .remuda.toml
eval "$(remuda shell-init zsh)"             # in ~/.zshrc
claude                                      # Claude Code on work, here only
```

Outside managed projects and pins, `claude` runs as it always did. A `.remuda.toml` that `remuda pin`
did not write, one that came with a clone say, is ignored until `remuda pin
--allow` trusts it.

## Claude Code artifacts

Use `remuda artifact` for plain HTML pages on any Claude plan. Each command
uses one verified Claude login. The login in other Claude Code sessions stays
in place.

```bash
remuda artifact list --account home --scope mine
printf 'Paste the page URL from the list and press Enter. '
read -r url
remuda artifact read "$url" --out original.html
cp original.html edited.html
# Edit the copy before publishing.
remuda artifact update "$url" edited.html --base original.html
```

Use `remuda artifact check --account NAME` to check a local login without
listing pages. Page requests also verify the account with Claude.
Choose `--account NAME` for a shared page or to override a recorded owner.
Otherwise a known link uses its owner. An unavailable or ambiguous owner
requires an explicit choice. Other calls use the enclosing `remuda run` login
or the active login. Managed routing still applies.

A read without `--out` shows metadata. Use `list --scope shared` or
`list --scope all` for shared pages and `--page-token` for another page.
Only `create FILE.html` starts a new page. An update checks the saved copy
when given, patches index.html against the current version and verifies the
result. Check the live page before retrying an interrupted publish. If Frame
acknowledges a create and verification fails, use the recovery link in the
error with the same account to check the page before creating another one.
Permanent deletion requires `delete URL --interactive` and typing the ID in a terminal.
Claude's private Frame API can change. Use Claude Code for comments, data and
specialized editors.

The hook shares the account records with the command. It warns on native
calls under another login and blocks a file-only republish that could make a
duplicate, including when a known file has no confirmed owner. The old
`REMUDA_ARTIFACT_SWITCH` setting has no effect in this version. If you
previously opted in, let those calls finish before upgrading. Keep all three
hooks shown by `remuda help skill`, including `PostToolUseFailure`.

If the hook warns about a pending restore, check the active login. Only a
successful archive prevents an older hook from switching logins again.
If the archive failed, restore write access and
[retry cleanup with the original session ID](brain/features/artifact-hook.md#retrying-a-failed-archive)
using this version of the hook. Do not repeat the publish.

Before rolling back, let all calls finish. Remove `REMUDA_ARTIFACT_SWITCH`
from the shell and any launch settings, then restart every opted-in Claude
Code session. Changing a shell variable leaves running sessions unchanged.
Check `.artifacts.json` in [the store](#the-store) for the affected session's
`completedRestore` and confirm no session still has a pending `restore`.
After a downgrade, use the original URL for edits. Older hooks can allow a
file-only publish to create a copy when the owner is unknown.

If the owner record cannot be saved, listings, metadata and verified
publishes keep their results and report `owner_recorded: false`. A successful
download still prints the file path and warns on stderr. Once the store is
writable, read the page with `--account NAME` to record the owner again.
Do not republish to repair the local record.

```bash
mkdir -p ~/.claude/skills/remuda   # or wherever your skills live
remuda help skill > ~/.claude/skills/remuda/SKILL.md
```

The skill tells sessions what a switch does to them, and holds the hook lines
to add to `~/.claude/settings.json`. `remuda doctor` says whether they are in.

## The page

`remuda serve` listens on `127.0.0.1:7429` and opens a page listing each CLI's
credentials, with use, refresh, label, rename and remove, an import button for
a live login nobody stored yet, and sign-in for a new account.

Choose **Sign in** to renew the same account. End any `remuda run` session
using that login first. For an active API key, **Sign in** is disabled.
Update the key in the CLI or its environment, then import it. For example,
after changing `Z_AI_API_KEY` in your shell, run `remuda import -p glm work --force`
to replace the stored GLM key named `work`.

If `remuda serve` reads the key from its environment, update the variable
where you launch the service and restart it. Changing your shell and
importing the key leaves the running page and unrestricted proxy using
the old key. Check that the page shows `glm/work` as active before
revoking the old key.

**Refresh tokens** on Status renews tokens that are due for refresh.
The page also shows how long each credential's tokens have left,
what `remuda doctor` finds (the
service, the refresh timer and its last run, the logins that need signing in
again), and, when
[TokenGauge](https://github.com/Arzaroth/TokenGauge) is installed, each login's
usage, read from TokenGauge's snapshot (only the login in use before
TokenGauge 0.37). A Quota view pools every login of a CLI into one
allowance and charts it over two weeks: what was left as TokenGauge recorded
it (0.54 or later, with closed windows from 0.61), and where it heads at the burn of the last 1, 3 or 6
hours, each reset filling its login back up, with each login's own burn
and when it runs dry beside it. A Versions view sets the installed remuda and
TokenGauge beside their latest releases and updates either. It keeps itself current: a change made from the CLI, by the
refresh timer or by a TokenGauge fetch shows within a couple of seconds.

When a provider announces an early refill, choose **Plan a reset** in Quota
or run `remuda reset plan codex --at "2026-12-26 16:00 PST"`. The page uses
your browser's time zone. The CLI accepts an explicit offset, UTC, PST or PDT.
Add `--login work --window weekly` to limit the forecast to one login's weekly
windows. By default it covers all logins and windows of that provider.
Use `remuda reset list` to find the ID for `remuda reset cancel ID`.

Quota projects each scheduled refill. Balanced auto mode and compatible
TokenGauge versions adjust pacing immediately. A plan spends no grant and
adds no available quota. If the refill is late, the plan awaits confirmation
for up to an hour. Each login's actual limits still apply.

Its Usage tab shows what was spent, per CLI, model and login, priced by
TokenGauge (0.52 or later, which remuda runs for it), and what the API proxy
answered: requests, outcomes, speed, latency and tokens per model, login and
key. Switch the daily chart between lines and stacked bars. You can group
the Spend table by model, CLI, login or day independently of the chart.
Spend is put to a login from what remuda records as it switches and runs
CLIs, so it starts from when you install this version.
Its Value view turns that into what a week of each login bought: API dollars
per percent of the weekly allowance, week by week, so a plan whose limits were
raised or cut shows as a step (TokenGauge 0.56 or later, which records each
week as it closes). One account keeps a single table across plan changes.
Estimates stay within each plan period. Choose **Fable only** to measure Fable spend against its
own limit. When you reset Fable, Value starts that meter at zero. The weekly
meter retains other models' usage, so Value measures weekly changes from
the first reading after the reset and shows any spend excluded before it.
Spend within the hour of a reset is prorated.

For each Claude login, **All models** estimates how much of the shared week $1
at API prices uses on each model, so you can see whether a dollar of one
model costs more of the plan than a dollar of another. A model at ×2 uses
twice as much of the week per dollar as the baseline. It reads the hourly
spend and the quota readings TokenGauge already keeps (0.62 or later, which
holds them for about five weeks) and asks Claude nothing. Models have to be
used in a changing mix to be told apart, and a rate too loose to trust shows
its likely range. Workload, use TokenGauge did not see and a plan or limit
that changed between weeks all move the estimates. Separate model limits
are excluded.

With several machines synced, TokenGauge (0.65 or later) says when each one
last reported, and what a machine spent since is not in the record. Hours
after the least recent report are left out of the table until that machine
reports again or has been silent for a week, and the login says so. When one
model's rate in two weeks differs by more than chance allows, a warning names
the weeks: models used in different weeks then do not compare.

The URL it prints carries an access token in its fragment. Every request must
send that token back and name this listener in its `Host` and `Origin`, so
another site open in the same browser cannot drive it. With
[remote access](#from-another-machine) on, the names you list are answered too,
to a browser signed in with the password.

`remuda open` opens the page a running `serve` shows, without the printed
URL. Installed with `--serve`, `remuda-serve.service` keeps one running (or
`open` starts it), and the token never reaches its journal.

### From another machine

The page answers only its own machine until you turn remote access on. Whoever
has the password can add, switch and delete logins and make proxy keys: treat
it as full control. On a server on Tailscale:

```sh
remuda remote password        # asks for it, or reads the first line of stdin
remuda remote on --listen "$(tailscale ip -4)" --name box --name box.tail1234.ts.net
```

Then open `http://box:7429` from any machine of the tailnet and type the
password. The browser stays signed in, over restarts too, until you sign out,
change the password or stay away for 90 days. A running `serve` picks the settings up within
seconds, and one started before Tailscale is up listens as soon as the address
appears. The page's Remote access view has the same settings, says whether the
firewall lets others in, and gives the command that opens the port.

On Linux, systemd starts a user's services when they log in and stops them
after their last logout. On a server nobody logs in to, have the page start at
boot and stay up:

```sh
sudo loginctl enable-linger "$USER"
systemctl --user enable --now remuda-serve.service
```

`remuda doctor` warns when remote access is on and either command is missing.
The settings, the password and `tailscale serve --bg` are kept over a reboot.

For https, let Tailscale carry it to loopback. `--loopback-only` drops the
direct http address:

```sh
remuda remote on --loopback-only --name box.tail1234.ts.net
tailscale serve --bg 7429     # https://box.tail1234.ts.net
```

- Over plain http outside Tailscale (or another VPN), the password, the
  session and the page cross the network unencrypted. Put https in front there.
- Do not publish it with `tailscale funnel`: a password alone is thin cover for
  a page on the open internet.
- Only the names given are answered, with no port or the page's own. Another
  reverse proxy has to run on the same machine, pass the `Host` through and set
  `X-Forwarded-Proto` and `X-Forwarded-For`.
- Wrong passwords make the address they come from wait longer and longer.
  `remuda open` on the machine itself is never slowed down.
- Browsers send cookies to every port of a host. Over http, give the page a name no
  untrusted web server shares.

Every CLI's account can be added from there. Claude shows a code to paste back
and Codex one to type, the rest work as they do locally. `remuda remote` shows
the settings, `remuda remote password` replaces a forgotten password and signs
every browser out, and `remuda remote off` ends it.

## Auto mode

While `remuda serve` runs, auto mode keeps each CLI on the most suitable of the
logins you allow and moves it off one that is full, using the usage figures
[TokenGauge](https://github.com/Arzaroth/TokenGauge) reports. It is off by
default; set it up on the Automation tab of each CLI's page, or in
`~/.config/remuda/config.toml`:

```toml
[schedules.workday]
days  = ["mon", "tue", "wed", "thu", "fri"]
hours = "09:00-18:00"

[auto.claude]
enabled = true

[[auto.claude.rule]]          # during work hours: work, then perso once work is full
when  = "workday"
order = [["work"], ["perso"]]

[[auto.claude.rule]]          # otherwise: perso; work only when its week resets before work hours
when    = "otherwise"
order   = [["perso"], ["work"]]
reserve = { work = "workday" }
```

A strict priority with room to spare before each limit, as a quota balancer
would keep it:

```toml
[auto.claude]
enabled  = true
dwell    = "1m"
ceiling  = 97                        # every window counts as full at 97%
ceilings = { IDC = 93, Axeo = 88 }   # their own, for their 5-hour window
fallback = "perso"                   # when every login is full, the active one too

[[auto.claude.rule]]
when  = "otherwise"
order = [["IDC"], ["Axeo"], ["perso"]]
```

To spend one login only up to a point, give it a ceiling of its own for its
other windows (the week, for Claude), and send the CLI back elsewhere once
it gets there, even onto a login that is maxed:

```toml
[auto.claude]
enabled             = true
long_ceilings       = { perso = 94 }  # perso's week is full at 94%
fallback            = "Axeo"
fallback_when_maxed = true            # go to Axeo even when it is maxed

[[auto.claude.rule]]
when  = "otherwise"
order = [["Axeo"], ["perso"]]
```

Logins are used in the order listed: the first one under its ceiling wins,
and the CLI goes back to an earlier one once it has room again. With
`balance = true`, the logins of a tier are ranked instead by the headroom
they would lose at their next reset, and a switch between them needs a 25%
better pick (`margin`). Unless the login in use is full, a switch waits at
least 30 minutes after the last one (`dwell`). Codex is
switched only while no Codex session runs. Antigravity needs TokenGauge 0.70.0
or later, and an `agy` that is already open keeps its account until it is
restarted. `remuda auto` shows what it would do and why.

## Keep-warm

A 5-hour window only starts at its first message. Keep-warm reopens a login's
window with the smallest request it takes as soon as it closes, so one is always running
and the next reset keeps coming: a 7am ping gives you an hour of the 7-12
window, then a fresh one at noon. Pick the logins on the Automation tab of each
CLI's page, or in `config.toml`:

```toml
[warm]
claude = ["work", "perso"]
codex  = ["work"]
```

It needs `remuda serve` and TokenGauge, and works for any login TokenGauge
reports a 5-hour window for. The login a CLI is on is pinged with the CLI's
own token and never refreshed by remuda.

## The proxy

`remuda serve` can also run an API proxy for OpenAI, Anthropic and Gemini clients,
switched on from the API proxy page, which also makes its access keys.

| Protocol | Base URL |
| --- | --- |
| OpenAI | `http://127.0.0.1:8317/v1` |
| Claude | `http://127.0.0.1:8317` |
| Gemini | `http://127.0.0.1:8317` |

```sh
ANTHROPIC_BASE_URL=http://127.0.0.1:8317 ANTHROPIC_API_KEY=rmd-... claude
```

The page's Shell field copies the matching `export` lines for the protocol
and key it shows.

For Gemini CLI, choose **Gemini** and API key mode. The copied settings use
`GOOGLE_GEMINI_BASE_URL` and `GEMINI_API_KEY`. Use a proxy model or alias,
for example `gemini --model gpt-5` with a Codex login. Gemini CLI requires
HTTPS outside loopback. Gemini clients can list models, generate or stream
a single answer, pass inline images and call functions. Token counting
requires a provider with a Messages count endpoint. See the [supported
requests](brain/features/proxy.md#what-a-client-sets).

For a client such as Open Code Review, use **Routing → API aliases** to
save a stable name like `ocr`, a policy and an ordered list of explicit
`provider/model` targets. Issue a scoped key with its own policy. The client
can request only that key's aliases. Both policies must allow the account on every
attempt. Only a 429 or 503 before output permits retry on a later target.
Check [provider permissions and review checkpoints](brain/features/routing.md#open-code-review-and-remaining-limits)
before deploying. Keep secrets away from untrusted PR code.

A key can name several aliases, and one of them as its fallback: a request
for any other model goes to the fallback instead of being refused. An alias
marked passthrough is the model's own name, sent to the provider its prefix
names, so it needs no targets. A key limited to Opus is then a passthrough
alias `claude-opus-5-5` and a key whose only alias, and fallback, it is.
Claude Code needs only the base URL and the key: its background requests for
other models are answered by Opus.

With an unrestricted local key, [Proxy mesh](#keep-tools-on-localhost-with-proxy-mesh)
can send a request to a paired machine. If the key used to pair that machine
is scoped, the peer resolves the requested alias or its configured fallback.
The key and alias policies select an allowed account, which may differ from
the active login.

When the key on the machine that answers is unrestricted, the model name
selects the CLI (`claude-*` Claude Code,
`gpt-*` Codex, `grok-*`, `kimi-*`, `glm-*`, or `provider/model`, which opencode
Go needs). The proxy uses that CLI's active login, so `remuda use`
switches the proxy too. When its access token expires, the next request
renews it immediately unless active refresh is off or a session holds it.
If the login needs a new sign-in, the error names the command to run on
the server. Any format reaches any CLI:
remuda translates where the CLI's endpoint speaks another, so Claude Code runs
on a Codex login with `--model gpt-5` and an OpenAI SDK on a Claude login.

For [prompt caching](brain/features/proxy.md#prompt-caching), remuda forwards
the session UUID from Claude Code's JSON user metadata to Codex. The device
and account IDs stay private. When translating Chat, Responses or Gemini
requests to Claude, remuda marks the system prompt and conversation for reuse.
Native Messages requests keep the client's cache settings.

The proxy listens on `127.0.0.1` unless "Reachable from other machines" is switched on,
which listens on every interface and shows the LAN address in the base URLs.
By default, keys and requests travel over plain HTTP. Configure HTTPS before
enabling access from other machines. When ufw or firewalld blocks the port,
the card shows the command that opens it (`sudo ufw allow in on eth0 to any port 8317 proto tcp`),
after `sudo ufw status numbered` when a deny for some machines may still refuse them.
On macOS 15 and later, LAN clients can reach a `serve` started by its
LaunchAgent as they are, but a connection remuda itself opens to a LAN address
fails with `EHOSTUNREACH` until remuda is allowed under System Settings,
Privacy & Security, Local Network. A `serve` started from Terminal or over SSH
is not held to it.

An authenticated `GET /remuda/v1/logins` on the same port lists each
login's CLI, name, sign-in state, refresh deadline and whether this key
can renew it. An unrestricted
key sees every stored login on the served CLIs. A scoped key sees only
verified accounts permitted by both the key and an applicable alias.
Checking status leaves credentials untouched.

To let a trusted client renew an existing login, select its key on the
API proxy card and turn on **Remote sign-in**. This is off for every key
by default. Run `remuda watch` on your desktop to pick up a permission
change immediately. The account must match the one already stored and be within
the key's permissions. API-key logins cannot be replaced this way. Use
HTTPS for connections from another machine.

### HTTPS for the proxy

#### Self-signed HTTPS

For a private server, open **API proxy → Proxy HTTPS** on its local page
(use an SSH tunnel for a headless server). Enter the HTTPS URL your desktop
will use, including the proxy port, then choose **Create self-signed certificate**.
Turn on the API proxy and **Reachable from other machines** for direct access.
Use **Copy pairing details** to transfer the URL and SHA-256 fingerprint
through a trusted channel. Copy the access key separately.

You can also run these commands on the server.

```sh
remuda proxy-https --self-signed --public-url https://192.168.1.20:8317
remuda proxy-https --show
```

Omit `--public-url` to keep the configured URL. If none is saved, Remuda uses
the detected LAN address and configured port. If first-time setup is interrupted,
retry with the same URL to restore the previous LAN setting over HTTPS.
On the desktop, pass the entire pairing string as one argument to
`remuda watch add 'https://192.168.1.20:8317#sha256=…' --name box`,
replacing the ellipsis with the full fingerprint. Alternatively, pass the
URL and `--fingerprint` separately. Enter the key at the prompt.

The watch checks the fingerprint, host and validity dates on every connection.
The certificate lasts one year. To replace it, confirm in the API proxy card
or repeat the generation command with `--replace`. Remove the old watch and
pair again with the new fingerprint. Other clients such as Claude Code and
Codex need their own certificate trust configuration. `--show` prints the
public certificate path, fingerprint and expiry even after expiration.
Keep the private key on the server.

#### Existing certificates and reverse proxies

On the machine running `remuda serve`, point the proxy at a PEM certificate
chain and its matching unencrypted private key. Use a DNS name on the
certificate and a chain your clients trust.

```sh
remuda proxy-https --cert /etc/remuda/fullchain.pem --key /etc/remuda/key.pem \
  --public-url https://proxy.example.com:8317
remuda doctor
```

Give the service user read access to both files and keep the key private.
Turn on the API proxy and "Reachable from other machines" on the page.
Remote clients must now use HTTPS on the existing proxy port. Copy the
base URL and a proxy key from the page. Local clients can keep using
`http://127.0.0.1:8317`. Each new TLS connection reads the files again,
so certificate renewal needs no restart. Status and `remuda doctor` warn
when the certificate has 14 days left.

If a reverse proxy already handles HTTPS, keep Remuda on loopback and set
only `remuda proxy-https --public-url https://proxy.example.com`. This
changes the URLs the page offers clients. It leaves Remuda's own transport
unchanged. Run `remuda proxy-https --off` to clear both settings and
bind Remuda's own listener to loopback. Existing keys and external forwarding
remain active. Disable forwarding at the reverse proxy or revoke the keys to
stop access through it. The web page has separate remote access settings.

If you temporarily run an older version without proxy HTTPS, leave
"Reachable from other machines" off. Turning it on there exposes HTTP.
When you upgrade again, Remuda reads the local HTTPS settings and keeps
remote sign-in enabled only for matching keys. Removing or rotating a key
in the older version still takes effect.

### Keep tools on localhost with Proxy mesh

1. On the machine with provider logins, enable the API proxy and configure
   [HTTPS](brain/features/proxy.md). Create a separate proxy key per gateway.
   Under **Proxy mesh → Peers → Incoming access**, enable its key. Sharing
   the order and names of that machine’s destinations is optional.
2. On the client machine, enable the loopback API proxy. Under **Proxy mesh →
   Peers**, pair the server using its HTTPS origin and key. For self-signed
   HTTPS, verify the fingerprint against the server’s local console.
3. Give tools the **local** unrestricted proxy key and the loopback URL
   in the table above. The new peer goes first. Under **Routes**, move or
   remove destinations and save the order. Include **This machine** with
   an independent login for local fallback. Remove it for remote-only use.

A peer sees each request sent to it and executes it directly. Credentials
for the provider stay there. Connection failures allow fallback by default.
Quota and provider declines before execution are opt-in. The gateway never
replays a partial reply. See [proxy mesh](brain/features/proxy.md#proxy-mesh).

**Before downgrading a remote-only gateway**, switch **API proxy** to
**Off** in the local console and keep it off while running the older
version. Stopping the service alone leaves the saved setting unchanged.
On restart, older versions ignore mesh routes and can run requests locally.

## How a switch works

For Claude Code, a switch rewrites two keys and nothing else: `claudeAiOauth` in
`~/.claude/.credentials.json` and `oauthAccount` in `~/.claude.json`. Both honour
`CLAUDE_CONFIG_DIR`. Running Claude Code sessions watch those files and adopt
the new login.

On macOS, Claude Code keeps its login in the login Keychain
(`Claude Code-credentials`), and remuda switches it there, through
`/usr/bin/security` and never with a token on its command line. Over SSH the
Keychain is locked: remuda then refuses to touch a login it holds and says to
run `security unlock-keychain` first. cursor-agent's login is in the Keychain
there too, and switched the same way.

For Codex, the whole of `~/.codex/auth.json` belongs to the login, so a switch
replaces it. It honours `CODEX_HOME`. Only ChatGPT sign-ins are stored: an API
key or personal access token has no account to switch between, and `use` asks
for `--discard` before replacing one. A Codex account is a seat: two people in
one ChatGPT Team workspace are two accounts.

For Grok (`~/.grok/auth.json`, honouring `GROK_HOME` and `GROK_AUTH_PATH`),
Kimi (`~/.kimi-code/credentials/kimi-code.json`, honouring `KIMI_CODE_HOME`)
and Cursor (`cursor-agent`'s `$XDG_CONFIG_HOME/cursor/auth.json`, which
`CURSOR_CONFIG_DIR` does not move), the whole file is stored, as for Codex.
A Grok switch replaces the x.ai sign-in and keeps any API key the file holds
beside it.
Cursor's IDE keeps its own login elsewhere, which remuda leaves alone. Kimi's
file names nobody, so remuda asks kimi.com whose login it is; offline, it
cannot tell which stored Kimi login is live, and `refresh` and `rm` leave Kimi
alone until it can.

For Antigravity, `agy` keeps one Google login both in the system keyring and in
`~/.gemini/antigravity-cli/antigravity-oauth-token-unified`, and a switch
writes both. On Linux that takes `secret-tool` (libsecret, or
`libsecret-tools` on Debian) when the session has a keyring. If `agy` has kept
a login in the keyring and it does not answer, remuda refuses to switch or sign
out, since that login would come back. Over SSH `agy`
reads the file only, and so does remuda there: a switch made over SSH does not
change the login the desktop's keyring holds. Only `agy` can renew its tokens,
so remuda runs it for that, on a private copy of the login. An `agy` that is
already open keeps its account until it is restarted. The Antigravity IDE keeps
its own login, which remuda leaves alone. `remuda run`, pins and project
routing do not cover Antigravity, because `agy` has no setting that moves its
login, and neither does the proxy.

An API key has no account behind it and never expires. opencode 2 keeps
opencode Go's key in its database, `~/.local/share/opencode/opencode.db`
(under `$XDG_DATA_HOME` when set, or the file `OPENCODE_DB` names), as one of
the accounts `opencode auth list` shows. A switch makes the stored key the active
one there, adding it when opencode does not hold it yet, and touches no other
provider's login. opencode 1, and opencode 2 before it has imported
`auth.json`, keep it in `auth.json` in opencode's data directory, and a switch
rewrites the `opencode-go` entry there and nothing else.
For GLM, remuda reads the first nonempty value of `Z_AI_API_KEY` and
`ZAI_API_TOKEN`.
A program cannot change a running shell's environment, so `use` says to run
`eval "$(remuda env glm/<name>)"` instead. The same goes for opencode when
`OPENCODE_API_KEY` or `OPENCODE_GO_API_KEY` is set, since it wins over the
stored key.
DeepSeek and MiniMax are switched in opencode's store the same way, in its
`deepseek` entry and in the MiniMax entry of the login's region (`minimax`,
`minimax-cn`, or their `-coding-plan` forms); a switch from one region to the
other moves the key out of the old region's entry. `DEEPSEEK_API_KEY` and
`MINIMAX_API_KEY` win over them. OpenRouter (`OPENROUTER_API_KEY`) and Copilot
(`GH_TOKEN`, which the GitHub and Copilot CLIs read) are switched by
`remuda env` only; Copilot also recognises the token `gh auth token` prints
as the live login, and never writes it.

Each CLI rotates the refresh token of the account it is signed into, so before
every command remuda copies the live login back into the credential it belongs
to. It matches on the tokens first and falls back to the account id. Claude's
account id lives in a different file from its tokens, so remuda confirms it
with the provider before trusting it; Codex keeps both in `auth.json`. remuda
refuses to switch away from a login that is not stored (`--discard` overrides),
and normally leaves an active credential to its CLI until the access token
has been expired for 15 minutes. `remuda refresh` and its timer then renew
it in place. An unrestricted proxy request can renew an expired access
token immediately, even during those 15 minutes.

If TokenGauge reports repeated live usage 401s for the same Codex access
token over that grace period, Remuda can renew a verified active login
before expiry, once Codex sessions have closed. Older TokenGauge versions
keep the usual expiry behavior. A second early attempt requires fresh quota
confirming recovery or a new sign-in. If the grant fails and the login stays
unusable, sign in again. In `config.toml`, `[refresh] active_after` sets the
timer grace in minutes and `active = false` turns off all active renewal.

Check `remuda ls` or `remuda doctor` for refused or expired sign-ins. The
page and `remuda run` also warn a week ahead when the provider supplies an
end date. Run `remuda login work` for Claude or `remuda login -p codex work`
for Codex. Close any Codex or associated `remuda run` sessions first.

The refresh timer also sends desktop reminders when a local sign-in has
7 days, 3 days or 24 hours left, then when you need to sign in again. If
your laptop was asleep, you get the most urgent reminder. Linux uses
`notify-send` and macOS uses Notification Center. Each reminder names the
login and shows the command to run. The timer works without TokenGauge
or an open Remuda page.

## The store

`$REMUDA_STORE`, else `$XDG_DATA_HOME/remuda/credentials`, else
`~/.local/share/remuda/credentials`:

```
claude/<name>.json        same shape as .credentials.json, claudeAiOauth only
codex/<name>.json         same shape as auth.json
grok/<name>.json          same shape as auth.json
kimi/<name>.json          same shape as kimi-code.json
cursor/<name>.json        same shape as cursor-agent's auth.json
antigravity/<name>.json   same shape as agy's token file
glm/<name>.json           {"key": ...}
opencode/<name>.json      {"key": ...}
deepseek/<name>.json      {"key": ...}
minimax/<name>.json       {"key": ..., "region": "global" or "cn"}
openrouter/<name>.json    {"key": ..., "management": ...}, management optional
copilot/<name>.json       {"key": ...}, a GitHub token
<cli>/<name>.meta.json    accountId (for Claude, the account and its
                          organization: <accountUuid>__<organizationUuid>),
                          email, capturedAt, label, the credential's
                          credsDigest, and Claude's oauthAccount block
.artifacts.json           Claude page owners, session file paths and
                          restore records from older artifact hooks
.proxy.json               proxy keys, port and HTTP listener settings
.proxy.local.json         certificate paths, HTTPS listener settings, public URL and renewal grants
.proxy-tls/               generated certificates and private keys, one directory per generation
.mesh.json                private peer keys, certificate pins, route order, fallback and incoming grants
.watch.json               watched machines, proxy keys, optional pins and last results
.sign-in-notices.json     last desktop reminder for each local login
.dirs.json                where the last interactive command found each
                          CLI's login, for the refresh timer
.rejected-<cli>-<digest>.json  capture time and digest of a refused refresh token
.codex-install-<digest>   pending Codex credential installation
.runs/<cli>/<name>/       a `remuda run` session's directory, until its
                          tokens are back in the store
.routing/rules.json       local project policies, account groups and aliases
.routing-pending          blocks launches during first setup
.routing-enabled          remembers that the rules are required
.shims/                   optional private Claude, Codex and Grok links
.pins.json                the .remuda.toml files allowed, with their digests
.remote.json              remote access: on or off, addresses and names
.remote-auth.json         the page password's hash and the hashes of signed-in
                          sessions, never exported
.log.jsonl                what remuda did, one event per line, for
                          `remuda log` and the page's Log; it moves to
                          .log.1.jsonl at 1 MiB, .log.lock guards both
.planned-resets.json      announced quota resets for forecasts and balanced
                          auto mode, also read by compatible TokenGauge versions
.usage-resets.json        confirmed Claude resets for Value, kept across
                          log rotations for the 400-day export plus a week
```

Files are 0600 and directories 0700. Other tools read the store: TokenGauge
shows a meter per stored credential (its ADR 0003 describes the contract).

## Caveats

remuda talks to the same OAuth endpoints and clients as Claude Code 2.1.322,
codex-cli 0.167.0, xAI's grok-build and MoonshotAI's kimi-code. They are not a
public API, and a release of any of them can change them. cursor-agent is
closed source: its refresh endpoint and sign-in are the ones the open-source
Cursor clients agree on, and the first to break. Antigravity goes through the
installed `agy` (checked with 1.6.2). Claude's banked resets are
listed only to a client sending Claude Code's own user agent, which remuda and
TokenGauge do; Anthropic can stop that at any time.

The proxy sends another client's requests on a Claude subscription as if
Claude Code had made them, and a ChatGPT subscription's as Codex. Both
providers' consumer terms allow their subscriptions only in their own CLIs,
and either can refuse such traffic or act on the account. Using it is your
call.

Keep-warm is automated traffic on a subscription too, around the clock. It is
the smallest request the provider takes, but it is not you typing.

## Development

Two independent Rust libraries live in this workspace.

- [remuda-core](crates/remuda-core/README.md) manages logins, the credential
  store, refresh and switching. Run `cargo test --locked -p remuda-core`.
- [remuda-proxy](crates/remuda-proxy/README.md) forwards inference requests
  with the host's own providers and client keys. Run
  `cargo test --locked -p remuda-proxy`. Claude Code request handling is opt-in.

Both work with Rust alone. The Remuda application connects them and builds the page.

```sh
mise install             # the pinned Rust (with llvm-tools), cargo-llvm-cov, shellcheck, Node, pnpm
(cd web && pnpm install) # the page's dependencies, which cargo builds into the binary
cargo test               # unit tests, plus tests/cli.rs driving the built binary
scripts/coverage.sh      # line coverage via cargo-llvm-cov, worst files first
scripts/coverage.sh --html
```

The `serve` page is a Solid app under `web/`. In `web/`:

```sh
pnpm test                # Vitest
pnpm build               # type-checks and builds the page into web/dist
pnpm dev                 # live reload against a running `remuda serve`
```

Nothing in the test suite reaches the network or a real CLI install. The OAuth
calls run against a local mock server, a Codex sign-in is completed through its
callback listener on an ephemeral port, and `tests/cli.rs` runs the binary
against a throwaway `HOME`. What stays uncovered on purpose is the process
surface in `main.rs`: `remuda --update` talking to GitHub, `login` reading stdin,
`serve` binding its port, and `browser.rs` starting a browser.
