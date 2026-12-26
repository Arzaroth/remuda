# DEC-20261226-c89282 Proxy HTTPS retry

**Kind** ADR

**Status** active

**Who** Codex chose a temporary origin in the main proxy file to retain the user's LAN choice during self-signed setup.

**When** 2026-12-26

**What** On first generation for an HTTP LAN proxy, write `lan: false` and the target origin in `pendingHttpsLan` together. Only self-signed setup for the same origin can recover that choice while HTTPS is absent. Commit the TLS companion before clearing the marker. Ordinary settings edits discard it.

**Why** Changing two files can be interrupted. A successful retry must keep the original reachability choice without allowing plaintext LAN traffic or applying it to another server name.

**Where** `src/proxy/settings.rs#persist` `src/proxy/settings.rs#self_signed` `src/serve.rs#certificate_state` `web/src/components/Pairing.tsx#Certificate` `web/src/types.ts`

**Tests** `src/proxy/settings.rs#interrupted_https_setup_recovers_lan_only_for_the_same_origin` `src/serve.rs#proxy_pairing_checks_the_leaf_before_saving_and_after_rotation` `src/proxy/settings.rs#older_proxy_edits_keep_tls_without_restoring_revoked_or_rotated_keys`

**Evidence** Blocking the companion file write in a synthetic store reproduced a successful retry stuck on loopback. DEC-20261226-f6c8f7 describes backward compatibility.

**Revisit** If storage gains atomic multi-file writes.

**Alternatives** Committing the TLS companion first leaves plaintext LAN enabled for a rollback during setup.

**Consequences** A failed first setup can restrict the listener to loopback until retried. Older writers may discard the marker. A completed setup uses the existing format.
