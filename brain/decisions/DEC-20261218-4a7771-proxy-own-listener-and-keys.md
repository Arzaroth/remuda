# DEC-20261218-4a7771 The proxy has its own listener, guarded by its own keys

**Kind** ADR

**Status** active

**Who** The maintainer committed it on branch feature/proxy (05a447e, c5f20f4). The commits do not say who first proposed it.

**When** 2026-10-21

**What** The proxy runs a second listener that reuses only the head reader and the connection slots. Its guard is an access key the client sends as an API key, checked before any body is read. It binds `127.0.0.1` unless the user switches on `lan`, which binds every interface with the same keys as the only guard and says on the card that traffic is in clear. Firewall commands are shown, never run. The keys sit in clear in the store's `.proxy.json`.

**Why** The page's listener reads bodies of at most 64 KiB, refuses chunked ones and buffers every answer, which its guarantees rest on; a proxy streams multi-megabyte requests and long answers. Proxy clients are SDKs and CLIs that know nothing of the page's token, `Host` and `Origin`. Opening a port needs root, and remuda never asks for it. Keeping the keys beside the credentials they give access to lets the page show and copy them again.

**Where** `crates/remuda-proxy/src/listen.rs#start` `crates/remuda-proxy/src/http.rs#read_head` `crates/remuda-proxy/src/http.rs#Slot` `crates/remuda-proxy/src/lib.rs#Backend.authenticate` `src/proxy/settings.rs#Settings.bind` `src/proxy/firewall.rs#check` `web/src/components/Proxy.tsx` `web/src/proxy.ts`

**Tests** `src/proxy/mod.rs#a_request_without_a_key_is_refused_in_the_clients_shape` `crates/remuda-proxy/src/listen.rs#a_chunked_body_is_put_back_together` `src/proxy/settings.rs#the_file_is_private` `src/proxy/firewall.rs#ufw_rules_say_which_ports_are_open` `web/src/proxy.test.ts`

**Evidence** Retired register entry of the same name, added in c5f20f4 on 2026-10-21. TLS is listed as hub work on the roadmap.

**Revisit** When the hub work adds TLS, or the keys need encryption at rest.

**Alternatives** Reusing the page's listener would break its body cap and buffering guarantees. Reusing the page token, Host and Origin checks would not fit SDK clients.

**Consequences** A LAN proxy is in clear until TLS lands, and the user opens the firewall port themselves.
