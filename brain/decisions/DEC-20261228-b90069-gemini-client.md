# DEC-20261228-b90069 Gemini client

**Kind** ADR

**Status** active

**Who** The maintainer requested a clean-room Gemini client protocol and separate inspection of CLIProxyAPI. The implementing agent chose the supported subset and adapter boundary.

**When** 2026-12-28

**What** Use a private client format for Gemini v1 and v1beta. On the shared v1 list path a Google key or SDK header selects Gemini unless the client explicitly specifies an Anthropic version. Authenticate before reading the body, use the path model and method for scope and streaming, then translate through the existing conversation and event types. Accept the Google header or query key only on Gemini model routes. Use the existing Messages counter where supported.

**Why** Gemini clients should reach existing aliases and logins. Adding a provider format would change the public Rust contract and imply an upstream or authentication flow that the host does not supply.

**Where** `crates/remuda-proxy/src/provider.rs#ClientFormat` `crates/remuda-proxy/src/listen.rs#gemini_method` `crates/remuda-proxy/src/http.rs#read_proxy_head` `crates/remuda-proxy/src/forward.rs#exchange` `crates/remuda-proxy/src/journal.rs#format_name` `crates/remuda-proxy/src/translate/mod.rs#answer` `crates/remuda-proxy/src/translate/parse.rs#gemini` `crates/remuda-proxy/src/translate/decode.rs#decode_with_tools` `crates/remuda-proxy/src/translate/encode.rs#gemini` `crates/remuda-proxy/Cargo.toml` `Cargo.lock` `web/src/proxy.ts#geminiNeedsHttps` `web/src/components/Proxy.tsx#Proxy` `web/src/styles.css` `brain/impact.json`

**Tests** `crates/remuda-proxy/src/translate/tests.rs` `crates/remuda-proxy/tests/attempts.rs#gemini_stream_errors_fail_accounting_without_accepting_the_route` `crates/remuda-proxy/tests/host.rs#gemini_routes_by_path_and_keeps_keys_local` `src/proxy/mod.rs#gemini_uses_the_upstream_token_counter_without_generating` `web/src/proxy.test.ts`

**Evidence** Maintainer request on 2026-12-28. [GenerateContent](https://ai.google.dev/api/generate-content), [models](https://ai.google.dev/api/models), [Gemini CLI configuration](https://geminicli.com/docs/reference/configuration/). A separate agent reported observable compatibility with CLIProxyAPI. The implementation uses Remuda’s own translation code. An isolated smoke test using @google/genai 3.12.0 with a mock backend exercised both versions.

**Clarification (2026-12-29)** The implementing agent reproduced the [review findings](https://github.com/Arzaroth/remuda/pull/155#issuecomment-8189173276) with mock traffic. Preserve requested framing and tool identities, reject unsupported structured output and validate complete argument objects before exposing calls to clients.

**Function calling (2026-12-29)** Following the [compatibility review](https://github.com/Arzaroth/remuda/pull/155#discussion_r5087903411), the implementing agent chose to reject `VALIDATED` requests. None of the three translations guarantees adherence to a declared argument schema. Silently using `AUTO` would also lose the allowed function list.

**Numeric validation (2026-12-29)** The implementing agent reproduced [rounding in tool schemas](https://github.com/Arzaroth/remuda/pull/155#discussion_r5089136036) and [silent candidate fallback](https://github.com/Arzaroth/remuda/pull/155#discussion_r5089136029). Preserve JSON decimals with `serde_json`’s `arbitrary_precision` feature and check bounds with integer arithmetic. Cargo shares this feature with other users of the same dependency in a build. Only an absent or null candidate count defaults to one. An explicit count must be the integer `1`.

**Revisit** When a native Gemini upstream or more than one candidate is required.

**Alternatives** Exporting a Gemini variant on the provider enum would break exhaustive matches in independent hosts. A separate proxy listener would duplicate authentication and policy enforcement.

**Consequences** Gemini clients use the proxy root and an available model or alias. Streaming uses JSON arrays by default and SSE with `alt=sse`. Token counts are unavailable for providers without a Messages counter. Model discovery shows the same scoped set as the other clients. The proxy gains no Google login or model entitlement.
