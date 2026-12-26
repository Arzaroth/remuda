# DEC-20261226-f6c8f7 Proxy local settings

**Kind** ADR

**Status** active

**Who** Codex chose separate local settings to preserve the maintainer's HTTPS and per-key renewal requirements through rollback.

**When** 2026-12-26

**What** Keep enabled state, port, HTTP LAN switch and key records in `.proxy.json`. Write the HTTP LAN switch as false while using native HTTPS. Keep certificate paths, HTTPS LAN switch, public URL and digests of opted-in key registrations in `.proxy.local.json`. Only a current key with matching ID, creation time, secret and scope can regain its opt-in.

**Why** Remuda 0.55.0 discards unfamiliar fields when rewriting the proxy file. A later upgrade must preserve key removal and rotation.

**Where** `src/proxy/settings.rs#Local` `src/proxy/settings.rs#registration` `src/proxy/settings.rs#File`

**Tests** `src/proxy/settings.rs#older_proxy_edits_keep_tls_without_restoring_revoked_or_rotated_keys` `tests/cli.rs#proxy_https_keeps_older_listeners_local_and_rejects_bad_updates` `src/export.rs#the_proxy_goes_across_without_its_client_keys`

**Evidence** PR #148 review and a synthetic rewrite using the 0.55.0 key format on 2026-12-26.

**Revisit** If proxy settings become versioned or old binaries refuse unknown fields.

**Alternatives** Restoring a full settings backup can also bring back revoked keys.

**Consequences** The two files are individually atomic. Write the compatible key file first so an interrupted HTTPS setup leaves LAN off. A deployment running an older version must keep LAN off until HTTPS is available again.
