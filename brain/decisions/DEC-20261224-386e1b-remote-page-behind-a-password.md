# DEC-20261224-386e1b Other machines reach the page with a password and named hosts

**Kind** ADR

**Status** active

**Who** The maintainer asked for it on 2026-12-24 and set the rules: off by default, a password before it can be on, named hosts only, no Tailscale identity as a login, no secret in logs, arguments, URLs, API answers or an export, and local use unchanged. The agent chose the mechanism and every figure below.

**When** 2026-12-24

**What** Amends DEC-20261218-f7c879. With remote access on, `serve` also answers the host names in `.remote.json`, on the addresses listed there and on loopback behind a front end such as `tailscale serve`. An API request for one of those names needs a session cookie, which the password gives, or the local token in `X-Remuda-Token`. A `Host` that is neither this listener's nor a configured name is still a 403, an `Origin` must be `http` or `https` with that same host, and a write that rests on the cookie must send one. Named by its own `127.0.0.1` or `localhost`, the page still takes the token alone. Forwarded headers are read only from a loopback peer. The password's argon2id hash and the SHA-256 of each session sit in `.remote-auth.json` (0600). Only a holder of the local token, or `remuda remote password`, sets the first password.

Agent defaults: 12 characters at least; sessions end 90 days after their last renewal, 64 at most; five free tries for each source (an address, or a public IPv6 /64), then 5 s doubling up to 15 minutes; 50 free tries for all sources together, then 30 s at most; the holder of the local token is counted apart from both.

**Why** On a headless server the page took an SSH tunnel and a token link from the command line for every browser. A password in a browser needs nothing installed. Named hosts keep DNS rebinding out where "any host" would let it in, and `SameSite=Strict` with the Origin check keeps other sites from using the cookie. A front end reaches loopback like a local browser does, so the host name, not the peer address, is what tells the two apart. A forwarded address from any other peer would let a guesser pick a new source for each try.

**Where** `src/remote/mod.rs#Settings.answers_to` `src/remote/auth.rs#File.verify` `src/remote/auth.rs#File.session` `src/remote/doors.rs#Doors.apply` `crates/remuda-core/src/capture.rs#save_login_if` `src/serve/remote.rs#App.admit` `src/serve/remote.rs#App.source` `src/serve/remote.rs#App.change_password` `src/http.rs#serve_remote` `src/interfaces.rs#here` `src/doctor.rs#remote_vital` `src/main.rs#RemoteCmd` `src/seal.rs#new_password` `systemd/remuda-serve.service` `Cargo.toml` `Cargo.lock` `web/src/remote.ts` `web/src/components/SignIn.tsx` `web/src/components/Remote.tsx` `web/src/lead.ts` `web/src/copy.ts` `web/src/App.tsx` `web/src/main.tsx` `web/src/hash.ts` `web/src/types.ts` `web/src/styles.css` `web/src/components/AddAccount.tsx` `web/src/components/Sidebar.tsx`

**Tests** `src/serve/remote/tests.rs` covers the guards, the front end, guesses, sign-out, a changed password, a restart and what an export holds. `src/remote/doors.rs#an_address_missing_at_startup_is_listened_on_once_it_appears` `src/remote/auth.rs#only_a_salted_slow_hash_is_kept_in_a_private_file` `src/remote/auth.rs#a_password_replaced_meanwhile_proves_nothing` `src/http.rs#pages_open_on_other_machines_leave_this_one_its_streams` `tests/cli.rs#remote_access_is_set_up_from_the_command_line_and_outlives_a_restart` `web/src/remote.test.ts` `web/src/lead.test.ts` `web/src/hash.test.ts`

**Evidence** Checked on 2026-12-24 with headless Chromium in one network namespace and `serve` in another, with a scratch store and mock providers: sign-in over plain http and through an https front end, a restart, a Claude login added by pasted code, a changed password and sign-out.

**Revisit** If `serve` gets TLS of its own, more than one user, or a login from an identity provider.

**Alternatives** Tailscale identity headers were ruled out by the maintainer. Putting the token in a link still needs the command line and leaves full access in browser history. Answering any `Host` once a password exists would open the page to DNS rebinding. A second port would need its own firewall rule and another address to remember. PBKDF2 needs no new crate but costs an attacker with a GPU far less than argon2id.

**Consequences** The password is full control of every stored login. Over plain http it crosses the network in clear, and the browser gives the page neither the clipboard API nor Web Locks, so `copy.ts` and `lead.ts` stand in. A browser sends cookies to every port of a host, so another web server on the same name can receive the session cookie over http; over https another server on that name receives it too, and can set it, since `__Host-` keeps out other host names and plain http, not other ports. A forgotten password is replaced on the machine itself.
