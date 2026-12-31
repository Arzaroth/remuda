# DEC-20261231-04554e Mark reusable prefixes on translated Claude requests

**Kind** Rule

**Status** active

**Who** The maintainer requested caching and mock-only verification for the Claude backend. The implementing agent chose two explicit ephemeral breakpoints.

**When** 2026-12-31

**What** Only the Claude adapter marks the last eligible system block and the last eligible top-level message block after translation. It accepts nonempty text, images, tool calls and tool results. Native Messages keep their cache policy. Counting tokens skips the hook.

**Why** Translation used to discard all cache hints. Two marks allow the system prefix and growing conversation to be reused independently. The provider enforces the model's minimum prefix length. OpenAI and Gemini input totals include writes, and cached counts include only reads.

**Where** `src/proxy/providers.rs#mark_last_cacheable` `src/proxy/providers.rs#cache_prompt` `crates/remuda-proxy/src/forward.rs#exchange` `crates/remuda-proxy/src/translate/decode.rs#messages` `crates/remuda-proxy/src/translate/encode.rs`

**Tests** `src/proxy/mod.rs#claude_caches_translated_prefixes_and_reports_reads_separately` `src/proxy/mod.rs#native_messages_keep_their_own_cache_breakpoints` `src/proxy/mod.rs#claude_codes_own_requests_pass_untouched` `src/proxy/mod.rs#an_api_key_goes_to_the_path_its_plan_draws_on` `src/proxy/mod.rs#gemini_uses_the_upstream_token_counter_without_generating` `src/proxy/providers.rs#cache_marks_skip_thinking_empty_text_and_nested_content`

**Evidence** [Anthropic prompt caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching) documents the four-breakpoint limit, eligible blocks, model-dependent minimums and default five-minute lifetime. Tests use synthetic streams to avoid risking a live subscription.

**Revisit** If the provider changes supported blocks, limits or usage accounting.
