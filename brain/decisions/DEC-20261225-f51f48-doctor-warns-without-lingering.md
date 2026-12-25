# DEC-20261225-f51f48 The doctor warns when a remote page would not start at boot

**Kind** Rule

**Status** active

**Who** The maintainer asked for the doctor warning and the README note. When it shows and how lingering is read are Claude's defaults.

**When** 2026-12-25

**What** Once remote access is on and `remuda-serve.service` is enabled for the user, the doctor warns when logind keeps no linger file for them, with `loginctl enable-linger` as the fix. It also warns when the service runs without being enabled, with `systemctl --user enable` as the fix. It says nothing while remote access is off or off systemd, and leaves a `serve` that is down or run by hand to its own check. remuda never turns lingering on itself.

**Why** systemd starts a user's services at their first login and stops them after the last logout. A headless server is where remote access is used, and there the page would be gone from a reboot until someone logs in over SSH. A service that was only started, as `remuda open` does, would not come back at all. Turning lingering on needs root and changes every service of the user, so it stays their call.

**Where** `src/doctor.rs#boot` `src/units.rs#linger_flag`

**Tests** `src/doctor.rs#a_page_other_machines_open_is_warned_about_when_it_would_not_start_at_boot` covers remote access on and off, the linger file there and missing, and a service that is not enabled, run by hand, down or not installed. No test asserts the path of the file.

**Evidence** `loginctl(1)` describes `enable-linger`. The built binary was run on 2026-12-25 with a scratch home and store on systemd 262: it warned for a user without the file, and not for one with it or with remote access off.

**Revisit** If logind keeps lingering elsewhere, or remuda installs a system service.

**Alternatives** Asking `loginctl` starts a process each time the page's state is made. Warning for auto mode and the proxy too would nag on every desktop, where someone logs in anyway.
