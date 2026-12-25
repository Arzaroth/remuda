# DEC-20261225-9e2f61 Grok sessions keep their own locks and leader

**Kind** Rule

**Status** active

**Who** The maintainer asked for full Grok support. What a session leaves out, which settings a routed launch refuses and how its spend is found are Claude's defaults.

**When** 2026-12-25

**What** A `remuda run` session of Grok links everything in `GROK_HOME` but the login file, under whatever name, and its locks, the short-lived xAI token, the registry of open sessions and anything named `leader*`. It runs without `GROK_AUTH`, `GROK_AUTH_PATH` and `GROK_LEADER_SOCKET`. A copy that must not renew has no `refresh_token` key at all. A routed launch refuses settings that give a model its own key or URL, name a credential helper, identity provider or endpoint, or patch the settings. A session's spend is the run's when the CLI's registry has it open for the process, or its summary names the session's directory and changed since the run began, and no other `run` line has it. Options the CLI takes without listing them are refused like the ones they stand for.

**Why** The CLI refuses an auth lock that is a link. A leader answers on the login it was started with, so a session reaching the shared socket would spend the other account. Grok ranks a model's own key and a credential helper above the login, so a policy could be spent around without a word. A refresh with an empty token would fail at the server, where a login without one is a case the CLI has.

**Where** `crates/remuda-core/src/grok.rs#run_spec` `crates/remuda-core/src/grok.rs#sessions_of` `crates/remuda-core/src/grok.rs#access_only` `crates/remuda-core/src/provider.rs#RunSpec` `crates/remuda-core/src/grok.rs#after_session` `crates/remuda-core/src/session.rs#is_own` `crates/remuda-core/src/session.rs#holds` `crates/remuda-core/src/attribution.rs#RunWatch` `crates/remuda-core/src/paths.rs#grok_home` `src/main.rs#run` `src/shims.rs#CLIS` `src/routing/launch.rs#check_grok` `src/routing/launch.rs#moves_grok`

**Tests** `crates/remuda-core/src/grok.rs#a_session_shares_grok_s_files_but_no_login_lock_or_leader` `crates/remuda-core/src/grok.rs#a_managed_session_on_the_live_login_cannot_renew_it` `crates/remuda-core/src/grok.rs#a_run_s_sessions_are_its_open_ones_and_those_started_in_its_directory` `src/routing/launch.rs#a_routed_grok_refuses_settings_that_spend_another_account` `tests/cli.rs#a_grok_session_and_a_nested_remuda_each_see_their_own_login`

**Evidence** Grok 1.0.116 was run on 2026-12-25 through `remuda run` with synthetic logins against a local endpoint, with no route to the network. Every request of the session carried its own account and the resumed conversation the live one. A headless run wrote no `active_sessions.json`, though the published source registers it, and its `summary.json` kept the `grok_home` that started it when another login resumed it. The refusal of a linked lock is a message in that binary. The order of credentials is in the user guide the CLI installs. Every option name in the published source was tried on the binary, which takes `--load`, `--workspace`, `--force-login` and `--header` without listing them. No real account was used.

**Revisit** If Grok gains an option that ignores its settings, moves its login out of `GROK_HOME`, or stops writing `grok_home` in a summary.

**Alternatives** Linking the locks as other files are would stop the CLI from refreshing. Taking the newest session folder for the run's would claim one the live login has open beside it.
