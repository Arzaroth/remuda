# DEC-20261231-745c7c Keep Claude Code sessions cacheable on Codex

**Kind** ADR

**Status** active

**Who** The maintainer requested prompt caching across Claude Code turns on Codex. The implementing agent chose a provider hook and limited session extraction to UUIDs in the observed JSON format.

**When** 2026-12-31

**What** After shaping a translated generation request, the provider may adjust the body and upstream for caching. The default does nothing. Only Messages parsing reads the session UUID from the JSON string in `metadata.user_id`. Only Codex sends it as `session-id`, moving nonempty instructions to the first developer input and leaving empty instructions. Missing or invalid sessions keep the previous translation.

**Why** In repeated growing prompts, the Codex backend reused the prefix when both the header and developer input were present. The generic Responses emitter also serves other providers. A provider hook keeps this behavior local and preserves native Responses requests.

**Where** `crates/remuda-proxy/src/provider.rs#cache_prompt` `crates/remuda-proxy/src/forward.rs#exchange` `crates/remuda-proxy/src/translate/mod.rs#Conversation` `crates/remuda-proxy/src/translate/parse.rs#claude_code_session` `src/proxy/mod.rs#cache_prompt` `src/proxy/providers.rs#cache_prompt`

**Tests** `src/proxy/mod.rs#codex_caches_only_the_session_and_translated_prompt` `src/proxy/mod.rs#invalid_session_metadata_is_ignored` `src/proxy/mod.rs#opencode_sends_each_family_to_its_makers_path` `src/proxy/mod.rs#codex_is_sent_none_of_the_fields_it_refuses`

**Evidence** The task supplied controlled Codex probes. A separate two-turn check with Claude Code 2.1.358 and the built proxy reported 5,044 cache reads and 18 uncached input tokens on the second turn.

**Revisit** If Claude Code changes session encoding or Codex changes prefix reuse.

**Alternatives** A prompt cache key alone did not recover hits. Forwarding arbitrary client headers or the whole user identifier would reveal unrelated data.

**Consequences** Codex can correlate turns by the client session UUID. The device and account fields stay out of the translation. Remuda neither invents a session nor stores a prompt cache.
