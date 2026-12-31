# The proxy

The [remuda-proxy library](../../crates/remuda-proxy/README.md) runs a second
listener in the `remuda serve` process beside the [page](web.md). Both
listeners use HTTP primitives from `remuda_proxy::http`. The library builds
without the page, the application or its credential store.

Remuda implements the library's read-only `Provider` interface for its own
provider objects in [the adapter](../../src/proxy/mod.rs).
[Inference](../../src/proxy/providers.rs) extends the credential provider
with the three request methods below. Core owns sign-in, refresh and switching.
The application owns client keys, firewall settings and proxy log storage. The optional `claude` feature supplies Claude Code inference request
handling. Remuda enables it explicitly.

## Control (`lib.rs`)

`App` holds a `proxy::Control` and a weak reference to itself, set by
`App::start` once `main` has put it in an `Arc`. `App::apply_proxy` reads
`<store>/.proxy.json` and its optional `.proxy.local.json` companion and passes the binding to `Control::apply`, which starts, moves or
stops the listener to match `enabled`, `port` and `lan`; a port it cannot bind is kept
as the error the page shows, and `/api/proxy/settings` answers it as an error.
It runs at start, after every `/api/proxy/settings`, and from `serve::watch`
whenever the store's files change, so a hand edit takes effect within seconds.
A file that cannot be read leaves the listener as it was and shows as the
card's error, without its content (serde's message would quote a key). The listener sees the app through the `proxy::Backend` trait
(`authorize`, `select`, providers, `whose` login a credential is, `record` for the request
log), which tests implement on their own.

## The listener (`listen.rs`)

Bound to `127.0.0.1`, or to `0.0.0.0` when `lan` is set (IPv4 only). The
key is the guard either way; `lan` adds nothing to it. The accept loop polls a stop flag every 50 ms, so
turning the proxy off frees the port. At most 32 connections at once; each
runs on its own thread.

1. The head is read within 10 s and 16 KiB. The same deadline covers the
   TLS handshake. `Backend::tls` returns the PEM paths for each connection.
   With TLS configured, only a loopback peer may send plain HTTP. The
   listener rechecks remote plaintext after reading the head in case the
   settings changed. rustls loads the certificate chain and matching key
   for each handshake. Invalid files fail the handshake. On disk, HTTPS
   stores the LAN switch as `httpsLan` in the companion and writes
   `lan: false` in the key file, keeping older listeners on loopback.
   Each socket read beneath rustls checks the remaining head, body or
   drain deadline, even when one plaintext read needs several TCP reads.
2. Clients authenticate with `Authorization: Bearer` or `x-api-key`.
   Gemini model routes additionally accept `x-goog-api-key` or the
   `key` query parameter. The head reader puts the latter after the real
   headers and discards the query. Only header authentication works on
   other routes. The key is checked against every
   key in `.proxy.json` in full, before any body is read
   (`Settings::matching`, which also says which key it was, for the log). No `Host` or
   `Origin` check: the key is the guard, the listener serves nothing but the
   proxy, and a browser cannot send a custom key header cross-site without a
   preflight the listener never answers. Treat query keys as secrets too.
3. `Expect: 100-continue` is answered, then the body is read, by
   `Content-Length` or chunked (at most 64 trailer lines), up to 32 MiB,
   with 30 s allowed between reads and 5 minutes in all, and must be a JSON
   object.

Refusals go out through the shared `close_with` and `write_head`, so a client
still sending a body reads the refusal rather than a reset. A client that
stops reading the answer is dropped after a minute of blocked writes.

Errors are written in the client's shape: Anthropic's
`{type: "error", error: {type, message}}` on `/v1/messages`, Gemini’s
`{error: {message, status, code}}` on Gemini routes, and OpenAI’s
`{error: {message, type, code}}` elsewhere.

## Self-signed proxy HTTPS

[Generation](../../src/proxy/settings.rs) writes a fresh certificate and
matching private key under a unique private directory before committing the
paths. During first setup on an HTTP LAN proxy, the primary file records
`lan: false` and a temporary `pendingHttpsLan` origin together. The marker
never enables HTTP. It lets self-signed setup restore the TLS LAN choice for
the same origin after an interruption. A successful write clears it after the
TLS companion is in place. See [the retry decision](../decisions/DEC-20261226-c89282-proxy-https-retry.md)
and [the interrupted write test](../../src/proxy/settings.rs)
`interrupted_https_setup_recovers_lan_only_for_the_same_origin`.
Only the local API proxy card can change these settings through the web.
The [watch verifier](../../src/watch/pin.rs) compares the full SHA-256 digest
of the leaf DER to the trusted fingerprint, then verifies that certificate
as its own trust anchor with rustls, including hostname, validity and the
handshake signature. No trust setting changes on the machine. The same
client configuration covers polling and both renewal requests.
See [DEC-20261226-070b7b](../decisions/DEC-20261226-070b7b-proxy-pairing.md)
and [rotation test](../../src/serve.rs) `proxy_pairing_checks_the_leaf_before_saving_and_after_rotation`.

## Read-only sign-in status

The authenticated `GET /remuda/v1/logins` calls `Backend::login_status`.
Independent hosts default to 404. Remuda waits up to two seconds for the
store lock, then rechecks the presented key against the current settings.
Only served providers contribute logins. A missing sidecar or malformed
entry in a provider being listed returns a generic 503 without identifying
any affected account. The desktop retains its last contact time and delivery
records until it receives a complete report. [The permission flag](../decisions/DEC-20261226-7a8ae3-watched-login-actions.md)
guides the desktop. Every request still checks current access. The response omits emails,
identity digests, tokens and quota details. It uses the proxy's existing
`Cache-Control: no-store` response header.
See [DEC-20261226-f794af](../decisions/DEC-20261226-f794af-proxy-sign-in-status.md).

## Sign-in requests

`POST /remuda/v1/login` requires a fixed-length JSON body of up to 16 KiB
and TLS outside loopback. `Backend::relogin` defaults to 404. Remuda
accepts `begin` with provider and name, then `finish` with the returned ID
and optional code. The server binds each attempt to its key, rechecks
scope before the grant and under the store lock before saving, and reads only
the requested login for those checks. Up to four calls may run at once.
A fifth gets 503. The exchange runs outside the store lock. A successful
completion returns `renewed: true`. If the save succeeds and the active CLI
write fails, the response carries `saved: true` and `installed: false`.
The proxy never passes provider error bodies or tokens to a client.

## Reaching it from other machines (`mod.rs`, `firewall.rs`)

An optional `publicUrl` HTTPS origin takes precedence in client examples.
It cannot include credentials, a path beyond `/`, a query or a fragment.
Otherwise, with `lan` set, the base URLs the page shows use `proxy::lan_address`, the
source address of the default route, found by connecting a UDP socket, which
sends nothing. With no route `host` is null, the URLs say `127.0.0.1`, which only this
machine can use (a client elsewhere puts this machine's address in by hand),
and the card and the settings answer say the LAN address was not found.
`firewall::check` then says whether something on this machine keeps other
machines out, reading only what needs no root:

| Firewall | On when | Port open when | Opened by |
| --- | --- | --- | --- |
| ufw | `ENABLED=yes` in `/etc/ufw/ufw.conf`; a `ufw.conf` that exists but cannot be read gives a null verdict with `sudo ufw status numbered` alone | the first `ufw-user-input` rule in `/etc/ufw/user.rules` for TCP on the port that is not limited (`-s`, `-d`, `--sport`, or a negated `! -i`; a rule on `-i` another interface than the default route's is skipped, and counts as limited when that interface is unknown) accepts it and no limited rule before it refuses some machines, or, when no such rule matches, `DEFAULT_INPUT_POLICY` in `/etc/default/ufw` is `ACCEPT` | `sudo ufw allow <rule>`, or `sudo ufw insert 1 allow <rule>` when a deny rule for every machine matched, since an appended allow would come after it. `<rule>` is `in on <interface> to any port <port> proto tcp` the interface being the default route's, so a deny on another interface stays; when `/proc/net/route` has no default route it reads `IFACE`, with a trailing comment saying to put the LAN's interface there, rather than opening every interface. A deny limited to some machines is left in place, with `sudo ufw status numbered` first to show it, its trailing comment saying such a deny still refuses those machines. When one comes before the deny for every machine, or after it on the same interface (where an allow inserted first would overtake it), the allow is `sudo ufw insert N allow <rule>`, the comment naming N as the first `DENY` or `REJECT` for the port to Anywhere from Anywhere, on that interface or on none, and asking for any deny or `limit` for some machines to be moved above it. A `limit` rule for some machines before the deny for every machine takes the same path, so the allow does not overtake its rate limit. Rules that cannot be read get `sudo ufw status numbered` too |
| firewalld | `firewall-cmd --state` succeeds | `firewall-cmd --zone=<zone> --query-port=<port>/tcp` says `yes`, the zone being that of the default route's interface (`proxy::default_interface`, from `/proc/net/route`), or the default zone when firewall-cmd says `no zone`, or the zone's `--list-all` gives `target: ACCEPT`; null when that listing has rich rules or cannot be had, since a rich rule can let some machines in or keep them out; and `--get-active-zones` names no zone bound to `sources:`, since such a zone takes the machines it names away from the interface's | `sudo firewall-cmd --zone=<zone> --add-port=<port>/tcp` for the running firewall, then the same with `--permanent` for the saved one; never `--reload`, which would drop runtime-only rules. When the zone lookup failed, both go on one line behind `Z=$(firewall-cmd --get-zone-of-interface=<interface>) && [ -n "$Z" ] &&`, so the shell asks again and adds nothing without a zone. A `--state` that fails to run (a timeout) gives a null verdict rather than no firewall. Interface and zone names outside `[A-Za-z0-9._@+-]` are single-quoted in every command |

On a machine with several interfaces, the one used is the default route's, for the LAN address and the ufw rule alike; a LAN on another interface needs its address and rule put in by hand. The two can still differ: the address is whatever the kernel's routing picks for `192.0.2.1`, policy rules and split routes included (a full-tunnel VPN gives the tunnel's), while the interface is the `00000000` row of the main table in `/proc/net/route`.

ufw is looked at first. `open` is null when ufw's rules or policy cannot be
read, when limited rules let some machines in that the verdict would keep out
(or the reverse), when the interface's zone or the active zones cannot be
learnt, when an active zone is bound to sources, or when firewall-cmd's
answer is neither yes nor no. A port opened by a firewalld service counts as closed. ufw's
`before.rules` and `after.rules` are not read, nor nftables or iptables set
by hand.

`/api/state` runs under the store's lock, so it never asks: `App::firewall`
answers the last verdict for the port and the address asked about (none for the
proxy; the page's [remote access](web.md#remote-access) asks for its own) and, once that is 10 s old, starts
`App::ask_firewall` on its own thread (one at a time). A verdict that changes
moves an entry of `App::fingerprint`, so `/api/events` tells the page to load
again. For the proxy it asks only while that is on with `lan`; for the page, for
each address it listens on besides loopback. The places are
`Places::etc`, `Places::search`, `Places::route` and `Places::lan_address`:
a temporary directory, none, a missing file and no address in tests.

## One-hop dispatch

[DEC-20261230-cae0ae](../decisions/DEC-20261230-cae0ae-proxy-mesh.md)
keeps the [library hook](../../crates/remuda-proxy/src/mesh.rs) optional.
The [listener](../../crates/remuda-proxy/src/listen.rs) authenticates first.
Only unrestricted loopback inference and model lists consult the gateway.
The separate mesh paths require HTTPS off loopback and an incoming grant.
They never re-enter dispatch. Gemini methods are normalized once. Only
the executing instance translates formats and records provider usage.

[Remuda](../../src/serve/mesh.rs) fetches authenticated
`GET /mesh/v1/capabilities` at pairing and on a background cycle with a
20 second pause. Reports cover the protocol and version, streaming, client
formats, live provider IDs and sample models or scoped aliases. Destination
names need a separate grant. Reports expire after 60 seconds. A failed
connection can suppress further attempts for ten seconds. An unknown
capability allows trying the peer, which always rechecks authorization.

The [transport](../../src/serve/mesh/transport.rs) sends the original
inference request to a fixed `/mesh/v1` path with the peer key and selected
client headers. It disables redirects, automatic retries and system proxies.
Only a connection failure before submission or an explicit preflight
`X-Remuda-Declined` response can advance, subject to the selected switches.
The executing proxy strips that header from provider replies. Forward
response bytes as read, flushing each chunk. A failed client write drops
the peer response. The gateway waits up to 120 seconds for response headers
and for each read. A timeout after sending ends the attempt without replay.
[Tests](../../src/serve/mesh/tests.rs) hold the last SSE
event until the tool receives the first and exercise pin rotation, dropped
requests, client cancellation, idle and active streams, truncated replies and local failover.

## Scoped keys (`scoped.rs`)

`settings::File` keeps scoped credentials in `scopedKeys` alongside the
legacy `keys` array. Old readers see only unrestricted keys. Rewriting
settings with an old binary can drop scoped keys. The authenticated page
gets the combined list. Both kinds stay out of exports.

The library calls `Backend::authorize` before reading the body. Its
default maps the original `authenticate` result to unrestricted access.
Remuda supplies a key ID and an optional scope: its aliases and a fallback.
With a scope, the library lists only its aliases and selects the alias a
request names, or the fallback for any other model name, which it refuses
when there is none. It calls
`Backend::select` for each attempt, which defaults to refusal.

[Remuda's selector](../../src/proxy/scoped.rs) rechecks the key,
[policy intersection](../features/routing.md#scoped-requests), quota,
leases, expiry and cooldowns under the store lock. It releases the lock
during provider identity checks and then repeats the selection under lock.
The credential and route must still agree. Temporary refusals set cooldowns
at header time. Only successful delivery sets a review preference.
Each attempt starts from the original client body and records its own
trace. The host gets it through `Backend::attempted`, with a number the
attempts of one client request share and whether another target follows.
Only a temporary refusal before output can advance to another
configured target. The proxy library never opens the credential store.

## Forwarding (`forward.rs`, `route.rs`)

For unrestricted keys, `route::route` turns the model into a provider and the model name to send.
`forward` then takes the provider's live login (`Provider::live`). On expiry it calls
`Backend::renew_expired`, which defaults to refusal. [Remuda](../../src/serve.rs)
shares the result of an in-progress renewal among requests for that provider.
A later request can retry after a transient failure. The server takes the
store lock, checks the current login and uses
the core active refresh path with zero grace. The engine rereads the login and
rejects a still-expired credential. It then asks the provider for its side of the request through four
`Provider` methods:

| Method | Says |
| --- | --- |
| `formats(model)` | The formats the endpoint takes for that model |
| `upstream(creds, format, model)` | Its URL and headers, token included |
| `shape(format, body, user_agent)` | Edits the body to what the endpoint accepts, or refuses it |
| `cache_prompt(body, session_id, upstream)` | Lets the provider configure caching after shaping a translated generation request |

What each provider sends:

- Claude: `api.anthropic.com/v1/messages?beta=true` with the bearer token,
  `anthropic-beta: claude-code-20250219,oauth-2025-04-20,interleaved-thinking-2025-05-14`,
  `x-app: cli`, `anthropic-dangerous-direct-browser-access: true` and Claude
  Code's user agent. A client that is not Claude Code
  itself (`User-Agent: claude-cli/...`) gets Claude Code's identity line as
  its first system block, its own system prompt after it.
- Codex: `chatgpt.com/backend-api/codex/responses` with the bearer token,
  `chatgpt-account-id` from `tokens.account_id` (the workspace) and
  `originator: codex_cli_rs`. The body is forced to `stream: true` and
  `store: false`, gets `instructions: ""` when it has none, and loses the
  API's sampling and storage fields.
- Grok: `cli-chat-proxy.grok.com/v1/responses` with the bearer token and the
  grok CLI's identity headers (`x-xai-token-auth`, `x-grok-client-version`,
  `x-grok-client-identifier`, `x-authenticateresponse`, its user agent), as
  grok 1.0.46 sends them: the chat proxy answers 426 to an older or unnamed
  client.
- Kimi: `api.kimi.com/coding/v1/{chat/completions,responses,messages}`, with
  the `X-Msh-*` device headers its OAuth calls already send.
- GLM: `api.z.ai/api/anthropic/v1/messages` and
  `api.z.ai/api/coding/paas/v4/chat/completions`, the paths the coding plan's
  quota draws on.
- opencode Go: `opencode.ai/inference/go/{anthropic,openai}/v1/...` by model
  family: `claude-*` Anthropic messages, `gpt-*` and `grok-*` responses,
  `gemini-*` none (opencode serves them only in Google's format), the rest
  chat completions.

On Anthropic requests the client's `anthropic-beta` values are added to the
provider's, each once, and `anthropic-version` defaults to `2023-06-01`. Of
the client's other headers only `anthropic-version`, `openai-beta`, `accept`
and the session headers Codex and its kind send (`session_id`, `session-id`,
`thread-id`, `version`, `x-client-request-id`) are passed on, and never over
one the provider sets. Translation drops these client headers. A provider can
set its own session header from the translated conversation.
`count_tokens` goes to the provider's messages URL with `/count_tokens`
added, or answers 501.

The upstream client has a 15 s connect timeout and no total one, since a
stream lasts as long as the model writes, and follows no redirect: one to
another host would carry an API key in `x-api-key`. The upstream status, content type,
`retry-after` and request id come back as they are, then the body, copied as
it arrives and flushed after every read, with `Connection: close`. A client
that goes away ends the copy and drops the upstream connection.

`GET /v1/models` lists `route::models` for every provider with a live login,
to every client, since translation lets any of them reach any model. Those
are examples; any name with the provider's prefix routes the same way.
The Grok names are the ones `grok models` listed on 2026-12-24. The ping's
model (`route::cheapest`) has to be one of the listed ones
(`the_cheapest_model_is_a_listed_one`): xAI retired `grok-code-fast-1`, which
was both, and answers it with a 404.

Tests run the listener on port 0 against `mockito` upstreams, through each
provider's `Api::local`; `ApiKey::inferring_at` does the same for GLM and
opencode Go.

## Translation (`translate/`)

The Gemini v1 and v1beta paths share the same handlers. At `/v1/models`,
an explicit Anthropic version takes precedence. Otherwise a Google key or
SDK header selects Gemini discovery and remaining clients get the OpenAI list.
Gemini uses the private `ClientFormat` so provider implementations retain
their existing public `Format` choices. The model path and method override
any body model or stream setting before scoped selection. Generation uses
the existing translators, including usage accounting, and writes model
parts, complete function calls and final usage. For Gemini, the
[decoder](../../crates/remuda-proxy/src/translate/decode.rs) gathers
interleaved Chat arguments by call index, ignoring null placeholders.
Each call keeps the position of its first fragment. Later arguments update
that call without moving any intervening text or thought summaries.
The [encoder](../../crates/remuda-proxy/src/translate/encode.rs) streams
leading text immediately. From the first tool block onward, it holds
the remaining parts in order until every argument object validates.
The [stream tests](../../crates/remuda-proxy/src/translate/tests.rs)
compare both JSON arrays and `alt=sse` events with the whole response.
The [Gemini parser](../../crates/remuda-proxy/src/translate/parse.rs)
matches function results by name and explicit ID, or in call order for
that name when the result omits the ID. Each result consumes one call.
Nullable function parameters keep their null alternative in JSON Schema,
including nested items and enums. Array bounds accept decimal digit strings
and whole numbers such as `1.0` within the unsigned 64-bit range.
The [proxy crate](../../crates/remuda-proxy/Cargo.toml) enables
`serde_json`’s `arbitrary_precision` feature so the parser can check the
original digits and exponent before converting a bound to an integer.
The [parser tests](../../crates/remuda-proxy/src/translate/tests.rs) use
raw JSON to check exact conversion through `18446744073709551615.0` and
rejection of fractional, negative and oversized bounds. The parser checks
each candidate count in both `generationConfig` and `generation_config`.
It validates both spellings of each array bound before keeping the camelCase
value when both are present. The same tests cover these duplicate fields.
The proxy rejects `VALIDATED` before forwarding because no translator
enforces the complete function schema.
If the encoder sends a terminal error after the HTTP 200 header,
[request accounting](../../crates/remuda-proxy/src/translate/mod.rs) marks
the stream as failed and [routing](../../crates/remuda-proxy/src/forward.rs)
withholds acceptance. The [attempt tests](../../crates/remuda-proxy/tests/attempts.rs)
verify both stream formats.
Only requested thought summaries are returned. Counts prefer a Messages
target and never fall back to generation. Model discovery reuses the
scoped catalogue. See [the decision](../decisions/DEC-20261228-b90069-gemini-client.md),
[host tests](../../crates/remuda-proxy/tests/host.rs) and
[translation tests](../../crates/remuda-proxy/src/translate/tests.rs).

When the client's format is not one the provider takes, `forward` sends the
provider's first format instead and puts `translate` on both sides.

The [provider hook](../../src/proxy/providers.rs) runs only on translated
generation requests. Token counts and native formats bypass it. By default
it leaves the request alone.

- [Codex](../decisions/DEC-20261231-745c7c-codex-prompt-cache.md) sends
  `session-id` when the [Messages parser](../../crates/remuda-proxy/src/translate/parse.rs)
  finds a hyphenated UUID in the `session_id` field of the JSON string
  `metadata.user_id`. Only this field survives. With that session, nonempty
  system text becomes the first developer message in `input` and
  `instructions` stays empty. Invalid or absent IDs leave the request alone.
- [Claude](../decisions/DEC-20261231-04554e-claude-prompt-cache.md) marks
  the last eligible system block and the last eligible message block with
  ephemeral `cache_control`. The search skips thinking and empty text and
  stops at the outer tool result. The translation builds fresh blocks, so
  there are at most two marks. Chat, Responses and Gemini count both reads
  and writes in total input and report only reads as cached. The journal
  also records the write count separately.

- **Request**: `parse` reads the client's body into a `Conversation` (system
  text, user and assistant turns of `Part`s: text, images, tool calls, tool
  results, thinking; tools, tool choice, limits, reasoning effort, whether it
  streams), and `emit` writes it out as an Anthropic, a Responses or a chat
  request, always streamed (chat asks for its usage chunk). Turns of the same
  role are merged; tool results lead their Anthropic turn, become
  `function_call_output` items for Responses and `tool` messages for chat.
  Anthropic's server tools and their calls, which carry no schema, are
  dropped.
- **Thinking**: an Anthropic thinking budget (under 4096 tokens low, under
  16384 medium, else high) or adaptive effort and an OpenAI reasoning effort
  map onto each other. Bound for Claude, a model from 4.6 on (read off the
  name, and any name without a version) gets `thinking: {type: "adaptive"}`
  and `output_config.effort`, which is all 4.7 and later take; an older one a
  budget of 2048, 8192 or 24576 with `max_tokens` raised past it. Thinking is
  left off when Claude would refuse it: a forced tool choice, or a last
  assistant turn with a tool call that does not open with Claude's own
  signed thinking.
- **Tool names**: Codex takes at most 64 characters. A longer name is cut and
  tagged with 8 hex digits of its SHA-256 (`Names`), and the answer's calls
  get the original back.
- **Signatures**: each provider refuses the other's, so a signature handed to
  a client in another format is tagged with its maker. An OpenAI reasoning
  item's `encrypted_content` reaches an Anthropic client as a signature
  prefixed `remuda-reasoning:`; Claude's reaches a Responses client as
  `encrypted_content` prefixed `remuda-claude:`. Sent back, each goes only to
  its maker, untagged (to a Responses endpoint with
  `include: ["reasoning.encrypted_content"]`), and is dropped anywhere else.
  A chat client has no field for either.
- **Answer**: `decode` reads the upstream's server-sent events, Anthropic,
  Responses or chat chunks, into `Event`s (start, text, thinking, signature,
  tool call, its arguments, usage, stop, error), and `encode` writes them in
  the client's format as they arrive: Anthropic's `message_start` /
  `content_block_*` / `message_delta` events, chat completion chunks ending in
  `[DONE]` (and a usage chunk when `stream_options.include_usage` asked for
  one), or the Responses events with their sequence numbers. A client that
  did not ask to stream gets one JSON body built from the same events. Usage
  counts every prompt token as input on the OpenAI side and splits off cache
  reads and writes on Anthropic's. Stop reasons map end turn and stop
  sequence to `stop`, max tokens to `length`, tool use to `tool_calls`; a
  Responses answer stops on tool use when it made a call. A summary part
  after the first opens with a blank line. A line of more than 16 MiB ends
  the stream.
- **Errors**: an upstream error status comes back with the provider's message,
  at most 500 characters, in the client's error shape. A stream that fails, or
  ends before saying how the answer stopped, ends with an error event in the
  client's format; for a whole answer, with the status its kind would have had
  (429 for a rate limit, 529 overloaded, 400 a bad request, else 502).

A client that asked Codex for a whole answer in Codex's own format is not
translated: Codex is sent a stream, and `translate::collect` returns the
completed response with the items Codex streamed, as it sent them, since the
completed event's own `output` can be empty. The client's session headers go
with it.

## The request log (`journal.rs`)

`forward` wraps the work in a `journal::Trace`, filled as the request goes:
the provider and model once `pick` has them, the login from `Backend::whose`
(the stored, verified entry whose refresh or access token the live login
holds), the upstream's status, the time to its headers and its
`request-id`, then what the client was told (`translate::Seen`). After it,
`Trace::request` turns that into an `inferfolio::usage::requests::Request` for
`Backend::record`, which `serve` appends to the store.

What the client was told depends on the path:

- **Passed through, streamed:** `translate::relay` writes each upstream read
  on to the client as it arrives and decodes the same bytes for the id and
  the last usage event, so nothing waits on the parsing.
- **Passed through, whole:** the body is kept, up to 8 MiB, and read once
  written (`translate::decode::whole`).
- **Translated:** `respond` notes the events it encodes, and the id becomes
  the one the encoder writes (`msg_`, `chatcmpl-` or `resp_` before the
  upstream's), which is what the client, and Claude Code's transcript, keep.
- **Collected Codex responses:** read from the completed response.

A write to the client that fails marks it `canceled`. Usage is logged with
input fresh, as the store format counts it: the decoders' input includes
cached tokens, so the cache reads and writes are taken out. A cache write
counts as the 5-minute kind.

## Usage attribution

Each billed attempt retains its selected scoped alias alongside the resolved
provider, model and login. A known client gets a fixed application label.
For session matching the journal carries a digest of the first nonempty
`session_id`, `session-id` or `thread-id` header. Raw headers and arbitrary
user agents stay out of attribution. Older journal readers ignore these fields.
See [forwarding](../../crates/remuda-proxy/src/forward.rs) and
[retry tests](../../crates/remuda-proxy/tests/attempts.rs).

## Sources

- [Cache policies and block tests](../../src/proxy/providers.rs) and [mock endpoint tests](../../src/proxy/mod.rs) `codex_caches_only_the_session_and_translated_prompt` and `claude_caches_translated_prefixes_and_reports_reads_separately`
- [src/proxy/mod.rs](../../src/proxy/mod.rs)
- [Library and backend](../../crates/remuda-proxy/src/lib.rs)
- [Provider interface](../../crates/remuda-proxy/src/provider.rs)
- [Claude inference adapter](../../crates/remuda-proxy/src/claude.rs)
- [HTTP primitives](../../crates/remuda-proxy/src/http.rs)
- [crates/remuda-proxy/src/journal.rs](../../crates/remuda-proxy/src/journal.rs)
- [crates/remuda-proxy/src/listen.rs](../../crates/remuda-proxy/src/listen.rs)
- [crates/remuda-proxy/src/forward.rs](../../crates/remuda-proxy/src/forward.rs)
- [crates/remuda-proxy/src/route.rs](../../crates/remuda-proxy/src/route.rs)
- [src/proxy/settings.rs](../../src/proxy/settings.rs)
- [src/proxy/firewall.rs](../../src/proxy/firewall.rs)
- [crates/remuda-proxy/src/translate/](../../crates/remuda-proxy/src/translate/)
- [crates/remuda-core/src/provider.rs](../../crates/remuda-core/src/provider.rs)
- [TLS handshake](../../crates/remuda-proxy/src/tls.rs) and [listener tests](../../crates/remuda-proxy/src/listen.rs)
- [Certificate rotation test](../../src/serve.rs) and [downgrade test](../../tests/cli.rs)
- [Visibility checks](../../src/proxy/scoped.rs) and [proxy status tests](../../src/serve.rs) `proxy_login_status_exposes_only_permitted_names_and_deadlines`
- [Remote sign-in](../../src/serve/relogin.rs), [key switch](../../web/src/components/Proxy.tsx) and [key and account tests](../../src/serve.rs) `proxy_relogin_requires_the_same_key_and_account`
