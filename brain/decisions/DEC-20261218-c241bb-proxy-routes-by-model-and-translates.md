# DEC-20261218-c241bb The proxy routes by model name, translates, and a Claude token goes out as Claude Code

**Kind** ADR

**Status** active

**Who** The maintainer committed it on branches feature/proxy and feature/proxy-translate (05a447e, e169e4e). The routing scheme follows CLIProxyAPI, an upstream project. The commits do not say who chose to send other clients' requests as Claude Code.

**When** 2026-10-21

**What** One base URL serves every client: the path gives the format, the model's prefix gives the provider, and `provider/model` covers a name two providers share. Requests go through one conversation shape and answers through one stream of events, with a parser, an emitter, a decoder and an encoder per format. A request from any client other than Claude Code that spends a Claude subscription token is sent with Claude Code's headers and its identity line as the first system block; Claude Code's own requests pass untouched.

**Why** One shape means a new format is one of each piece rather than a translator per pair of formats, as CLIProxyAPI has. A Claude subscription token is accepted for Claude Code's own requests only. Doing this for another client is against Anthropic's consumer terms, and the README says so.

**Where** `crates/remuda-proxy/src/route.rs#route` `crates/remuda-proxy/src/translate/mod.rs#Conversation` `crates/remuda-proxy/src/translate/parse.rs#parse` `crates/remuda-proxy/src/translate/emit.rs#emit` `crates/remuda-proxy/src/translate/decode.rs#decode` `crates/remuda-proxy/src/translate/encode.rs#stream` `crates/remuda-proxy/src/translate/sse.rs#Reader` `crates/remuda-proxy/src/claude.rs#shape` `src/proxy/providers.rs`

**Tests** `crates/remuda-proxy/src/route.rs#the_prefix_picks_the_provider` `crates/remuda-proxy/src/route.rs#a_provider_prefix_wins_and_is_taken_off` `crates/remuda-proxy/src/translate/tests.rs` covers each format pair. `crates/remuda-proxy/src/claude.rs#another_clients_request_opens_with_claude_codes_line` `src/proxy/mod.rs#claude_codes_own_requests_pass_untouched`

**Evidence** Retired register entry of the same name, introduced in c5f20f4 and extended with translation in e169e4e on 2026-10-21.

**Revisit** If Anthropic's terms or Claude Code's identity line change, or a fourth format is added.

**Alternatives** A translator per pair of formats, as CLIProxyAPI has.

**Consequences** Sending another client's request as Claude Code breaks Anthropic's consumer terms; users are warned in the README.
