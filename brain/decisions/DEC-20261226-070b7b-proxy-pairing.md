# DEC-20261226-070b7b Proxy pairing

**Kind** ADR

**Status** active

**Who** The maintainer agreed to self-signed proxy HTTPS with fingerprint pairing and asked for web controls. Codex chose explicit rotation, a one-year lifetime and local administration.

**When** 2026-12-26

**What** Generate a private key and a certificate for the proxy URL's DNS name or IP. Keep the existing listener and file-backed TLS settings. Require an explicit replacement. Pair by copying the full SHA-256 leaf fingerprint over a trusted channel. Bind it to the saved key, status checks and both steps of sign-in. Only local web sessions manage certificates and watches.

**Why** A private server may have no public DNS or certificate authority. Sending the key to an unverified endpoint or accepting a changed certificate on first contact would defeat authentication.

**Where** `Cargo.toml` `Cargo.lock` `src/main.rs#ProxyHttps` `src/proxy/settings.rs#self_signed` `src/watch.rs#Key` `src/watch/login.rs#send` `src/watch/pin.rs#verify_server_cert` `src/serve.rs#certificate_state` `web/src/components/Pairing.tsx#Certificate` `web/src/components/Health.tsx#AddWatch` `web/src/components/Proxy.tsx#Certificate` `web/src/proxy.ts#pairingTarget` `web/src/types.ts` `web/src/styles.css`

**Tests** `src/serve.rs#proxy_pairing_checks_the_leaf_before_saving_and_after_rotation` `src/serve.rs#watched_sign_in_uses_the_pin_for_both_requests_and_refresh` `src/watch/pin.rs#matching_fingerprint_still_requires_the_right_host_and_dates` `tests/cli.rs#proxy_https_generates_private_files_and_requires_explicit_rotation` `web/src/proxy.test.ts` `tests/cli.rs#proxy_https_rotation_reuses_the_saved_origin_until_overridden` `tests/cli.rs#proxy_https_show_reports_invalid_dates_without_offering_pairing`

**Evidence** The maintainer requested web setup after the 0.56.0 release. DEC-20261226-709272 introduced file-backed HTTPS. DEC-20261226-15eb25 introduced watches.

**Revisit** If clients support automated trust provisioning or key rotation.

**Alternatives** System-wide trust would affect unrelated clients. A reverse proxy or a publicly trusted certificate remains available.

**Consequences** Pair again after replacing a pinned certificate. Other API clients configure trust independently. Generating a certificate leaves proxy enablement and reachability unchanged.
