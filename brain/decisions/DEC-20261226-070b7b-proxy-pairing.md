# DEC-20261226-070b7b Proxy pairing

**Kind** ADR

**Status** active

**Who** The maintainer agreed to self-signed proxy HTTPS with fingerprint pairing and asked for web controls. Codex chose explicit rotation, a one-year lifetime and local administration.

**When** 2026-12-26

**What** Generate a private key and a certificate for the proxy URL's DNS name or IP. Keep the existing listener and file-backed TLS settings. Require an explicit replacement. Pair by copying the full SHA-256 leaf fingerprint over a trusted channel. Bind it to the saved key, status checks and both steps of sign-in. Only local web sessions manage certificates and watches.

**Why** A private server may have no public DNS or certificate authority. Sending the key to an unverified endpoint or accepting a changed certificate on first contact would defeat authentication.

**Where** `Cargo.toml` `Cargo.lock` `src/main.rs#ProxyHttps` `src/proxy/settings.rs#self_signed` `src/watch.rs#Key` `src/watch/login.rs#send` `src/watch/pin.rs#verify_server_cert` `src/serve.rs#certificate_state` `web/src/components/Pairing.tsx#Certificate` `web/src/components/Health.tsx#AddWatch` `web/src/components/Proxy.tsx#Certificate` `web/src/proxy.ts#pairingTarget` `web/src/types.ts` `web/src/styles.css`

**Tests** `src/serve.rs#proxy_https_reloads_files_without_downgrading_a_failed_handshake`

**Evidence** The maintainer requested web setup after the 0.56.0 release. DEC-20261226-709272 introduced file-backed HTTPS. DEC-20261226-15eb25 introduced watches.

**Revisit** If clients support automated trust provisioning or key rotation.

**Alternatives** System-wide trust would affect unrelated clients. A reverse proxy or a publicly trusted certificate remains available.

**Consequences** Pair again after replacing a pinned certificate. Other API clients configure trust independently. Generating a certificate leaves proxy enablement and reachability unchanged.
