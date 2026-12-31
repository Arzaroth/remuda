# The proxy

`remuda serve` can also run an API proxy: one local endpoint that any OpenAI,
Anthropic or Gemini client can point at, answered by whichever CLI login the model
name picks. It is off until it is switched on, from the page's API proxy card
or by setting `enabled` in its settings file.

[Routing](routing.md#scoped-requests) can issue a key limited to some aliases,
one of them optionally a fallback for every other model, and a policy. The active-login and model selection rules below apply to
unrestricted keys. Scoped requests use the intersection of key and alias
permissions without switching the global login.

## What a client sets

| Protocol | Base URL | Key sent as |
| --- | --- | --- |
| OpenAI | `http://127.0.0.1:8317/v1` | `Authorization: Bearer <key>` |
| Claude (Anthropic) | `http://127.0.0.1:8317` | `x-api-key: <key>` or a bearer token |
| Gemini | `http://127.0.0.1:8317` | `x-goog-api-key: <key>` or a bearer token |

There is no endpoint per client: the path says the format and the model says
the provider. `ANTHROPIC_BASE_URL=http://127.0.0.1:8317` with
`ANTHROPIC_API_KEY=<key>` points Claude Code at it; an OpenAI SDK takes
`base_url` and `api_key`, or reads `OPENAI_BASE_URL` and `OPENAI_API_KEY`.
The page copies both `export` lines for the chosen protocol and key.
Gemini CLI in API key mode uses `GOOGLE_GEMINI_BASE_URL` and `GEMINI_API_KEY`.
Use HTTPS for a LAN address. Pick an existing model or alias. Selecting
the Gemini protocol does not add a Google login. Prefer the key header
because intermediaries can log query strings.

Gemini accepts both `/v1` and `/v1beta` for the routes below.
For the shared `GET /v1/models` path, use the Google API key header or
the Google SDK client header to request the Gemini list format. Omit
`anthropic-version`, which selects the Anthropic list.

Gemini requests support text, system instructions, inline images, function
declarations, calls and results, sampling controls and optional thought
summaries. Omit `candidateCount` or set it to the integer `1`. A null
value also defaults to one. Other values return 400.
`streamGenerateContent` streams a JSON array
by default. Use `?alt=sse` for server-sent events. Requests for an output
schema or a MIME type other than `text/plain` return 400 before generation.
For function calling, use `AUTO`, `NONE` or `ANY`. In `ANY` mode,
`allowedFunctionNames` restricts the available functions. `VALIDATED`
returns 400 because these routes cannot guarantee schema enforcement.
Hosted tools, uploaded files and embeddings are outside this subset.
Counts accept either `generateContentRequest` or `generate_content_request`
and use the provider's Messages endpoint when available. Other routes return 501. See [the decision](../decisions/DEC-20261228-b90069-gemini-client.md).

| Path | Format |
| --- | --- |
| `POST /v1/chat/completions` | OpenAI chat completions |
| `POST /v1/responses` | OpenAI responses |
| `POST /v1/messages`, `/v1/messages/count_tokens` | Anthropic messages |
| `GET /v1beta/models`, `GET /v1beta/models/{model}` | Gemini list and lookup |
| `POST /v1beta/models/{model}:generateContent`, `:streamGenerateContent`, `:countTokens` | Gemini generation, streaming and counting |
| `GET /v1/models` | Anthropic with `anthropic-version`, otherwise Gemini with `x-goog-api-key` or `x-goog-api-client`, otherwise OpenAI |
| `GET /remuda/v1/logins` | Read-only sign-in status for the logins this key can use |

Each entry in `logins` contains `provider`, `name`, `state`, `canRelogin`
and `refreshTokenExpiresAt` (Unix milliseconds or null). `canRelogin`
requires a verified account, a supported provider and an opted-in key. The states are `ok`,
`expiring` within a week, `needsSignIn` for expired or refused refresh
tokens, and `unverified` for a credential whose sidecar no longer matches.
Checking status never tries to repair a credential or renew a token.

## Renewing an existing login

Select a key on the proxy card and switch on Remote sign-in. Every key
starts with this permission off. The key must already cover the verified
login. Turning the switch off or deleting the key cancels pending sign-ins
for that key. API-key providers require local setup. The account must match
and the proxy never accepts a force flag.

## Proxy mesh

The [console](../../web/src/components/Mesh.tsx) pairs up to 16 peers.
Each needs an HTTPS origin, a proxy key explicitly enabled for incoming
mesh use, and for self-signed HTTPS the fingerprint verified on that host.
Plain HTTP is accepted only on numeric loopback. A remote sign-in key
cannot also grant mesh access. Removing incoming permission stops mesh
calls. Delete the proxy key as well to revoke ordinary API access.

An unrestricted loopback request follows the saved order, initially just
**This machine**. Pairing adds a peer first. Tools keep their local key.
A peer sees the prompt and executes it using its own login or the peer
key’s scope. A scoped client key always uses local policy. No peer can
forward a mesh request. Model lists include the latest known remote
models and aliases. The agents do not exchange account identities or tokens.

A gateway skips destinations that lack a matching capability. A refused,
unreachable or timed-out connection before sending can try the next
destination by default. **Quota exhausted** uses a fresh named reading
on the executing machine. **Provider unavailable** covers a preflight
refusal, for example when a previously available login disappears.
Both switches start off. Scoped peers evaluate their own policy and
return its result. Authentication errors, certificate failures, raw upstream
429 or 503 responses, uncertain sends and partial output never trigger replay.
After sending a request, the gateway stops if the peer stays silent for
120 seconds. Each chunk restarts that wait.

The [gateway](../../src/serve/mesh.rs) logs the most recent 40 destination
events in memory. The executing machine owns provider usage. Local fallback
needs an independently signed-in login. A remote-only order limits mesh
traffic from local unrestricted clients. Older binaries ignore that order.
For remote-only use, turn **API proxy** off before downgrading and leave
it off on older versions. [Startup](../../src/serve.rs) restores the saved
setting even after a service stop.
See the [integration tests](../../src/serve/mesh/tests.rs).

## Which login answers

The model's prefix picks the provider: `claude-*` Claude Code, `gpt-*` and
`codex-*` Codex, `grok-*` Grok, `kimi-*` Kimi, `glm-*` GLM. `provider/model`
names the provider outright and is taken off before the request goes on, which
is the only way to reach opencode Go, whose models carry other makers' names
(`opencode/glm-4.6`). Cursor's and Antigravity's APIs are not ones the
proxy speaks.

An unrestricted request spends that provider's active login, the one `remuda use` made
live, read again on every request, so a switch switches the proxy too. The
proxy [renews an expired access token on demand](../decisions/DEC-20261226-aff1a5-proxy-expiry.md)
without the [timer grace](refresh.md#the-active-login). It respects the
session checks and the active refresh opt-out. A dead login answers 401
with the sign-in command even if the server could not save the refusal.
Concurrent requests for that provider share one renewal attempt. A temporary
failure or signed-out CLI answers 503.
Scoped routing still skips expired credentials. See [proxy tests](../../src/serve.rs).

Any client format reaches any provider. Each provider's endpoint speaks
some formats; a request in another is translated on the way in and its answer
on the way out:

| Provider | Formats |
| --- | --- |
| Claude Code | Anthropic messages |
| Codex | OpenAI responses, streamed only |
| Grok | OpenAI responses |
| Kimi | all three |
| GLM | Anthropic messages, OpenAI chat completions |
| opencode Go | the format of the model's maker |

So Claude Code can run on a Codex login with `--model gpt-5`, and an OpenAI
SDK can use a Claude login. Text, images, tools and their results, reasoning,
stop reasons and token counts carry over, streamed or not. Claude models
from 4.6 on think adaptively at the effort the client asked for, older ones
on a token budget. What does not carry over: Anthropic's server tools (web
search and the like) are dropped on the way to an OpenAI endpoint; reasoning
from one provider is not handed to another (each refuses the other's
signatures), and a chat client, with no field for Claude's signatures,
loses Claude's thinking on the turn after a tool call; and `count_tokens`
works only on a provider that takes Anthropic requests. A request that Codex gets without
`stream: true` is streamed from Codex all the same and answered whole.

### Prompt caching

When Claude Code sends a session UUID in its JSON user metadata, Remuda
passes that UUID to Codex so repeated turns can reuse the prompt. The device
and account identifiers stay out of the translated request.

For Chat, Responses and Gemini requests translated to Claude, Remuda marks
the system prompt and conversation for [ephemeral caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching).
Short prefixes may fall below the model's minimum. Cache writes can cost
more than ordinary input and hits can reduce the cost of later turns.
Native Messages clients keep their own cache settings.

## Access keys

The card makes keys (`rmd-` and 32 random bytes), shows one masked with a
button to reveal or copy it, and removes them. With no key, every client is
refused. Keys, `enabled`, `port` and `lan` live in `<store>/.proxy.json` (0600),
beside `.last-refresh.json`, outside any provider's directory. The private
[`.proxy.local.json`](../decisions/DEC-20261226-f6c8f7-proxy-local-settings.md)
stores HTTPS, the public URL and per-key renewal permissions. Older versions
leave it alone when editing keys. Keep LAN off while running an older version. Switching the
proxy on or off, or changing its port, takes effect at once, from the page or
from a hand edit of the file; a port that cannot be bound is said on the card.

## Other machines

The card's "Reachable from other machines" switch (`lan`) makes the proxy
listen on every interface instead of `127.0.0.1`, and its base URLs and
`export` lines then carry this machine's LAN address unless a public URL is set.
With the default HTTP transport, keys and requests travel in clear.

Run `remuda proxy-https --cert CHAIN.pem --key KEY.pem` on the server
to require HTTPS from other machines. The service must be able to read
the chain and unencrypted private key. Local HTTP clients keep working.
Add `--public-url https://proxy.example:8317` for the origin clients use,
including the port when it differs from 443. The certificate must cover
that host. An external HTTPS terminator can forward to loopback and use
`--public-url` alone. This setting changes the page's examples only.
`--off` clears the certificate paths and public URL and switches LAN off.
The page's own listener is unchanged.

### Self-signed certificates

Use **Proxy HTTPS** on the local API proxy card or
`remuda proxy-https --self-signed --public-url https://server.example:8317`.
The URL determines the certificate's name or IP. Without an override the CLI
keeps the configured URL, falling back to the LAN address and configured port.
An interrupted first setup for a LAN proxy leaves HTTP on loopback. Retrying
the same origin restores LAN over HTTPS. Clearing the setting cancels recovery. Check that clients can reach the advertised port. Copy pairing
details to desktop Status or use `remuda proxy-https --show` for the
fingerprint, expiry and public certificate path. Expired and future certificates
show the date problem and omit pairing details. The proxy key travels
separately. Client trust for inference is independent of watch pairing.

The certificate lasts one year. Confirm replacement in the card or supply
`--replace` with `--self-signed`, then pair desktops again. See
[the generation and rotation test](../../tests/cli.rs)
`proxy_https_generates_private_files_and_requires_explicit_rotation`,
`proxy_https_rotation_reuses_the_saved_origin_until_overridden` and
`proxy_https_show_reports_invalid_dates_without_offering_pairing`.

### LAN access

On macOS 15 and later, accepting connections from the LAN needs no
permission, but a connection remuda opens to a LAN address, from `serve` run
as a LaunchAgent, fails with `EHOSTUNREACH` until remuda is allowed under
System Settings, Privacy & Security, Local Network; a `serve` started from
Terminal or over SSH is not held to it ([macos.md](../architecture/macos.md#the-proxy-on-the-lan)).
While it is on, the card looks for ufw or firewalld and, when one blocks the
port or its rules cannot be read without root, shows the commands that open
it, with a copy button, a moment after the switch, since asking firewalld
takes a while. A machine with neither, or with rules set straight in
nftables, gets no notice. When no LAN address can be found (no default
route), the status line says so in red; the base URL and the Shell exports
then still read `127.0.0.1`, which only this machine can use, so a client
elsewhere needs this machine's address put in by hand.

## The request log

Each forwarding attempt gets a separate log entry. When a scoped request
falls back after a 429, the first entry records the 429 and the next
records the outcome of the new attempt. Only the final response reaches
the client.

Remuda writes `<store>/.proxy-requests.jsonl` and rotates it to
`.proxy-requests.1.jsonl` at 8 MiB. Each line identifies the time, provider,
model, stored login and key ID. The key itself stays private. The entry
includes the client format, streaming flag, HTTP status, time to headers,
total duration, token counts, message ID and request ID. Outcomes are
`ok`, `failed` or `canceled` if the client disconnected first.

Remuda skips token counts and refusals before provider selection. A
refusal after selection, such as an expired login, records a failed attempt.
TokenGauge reads the same `inferfolio::usage::requests` format and matches
message IDs with Claude Code transcripts to count a request once and
attribute it to the login recorded here.

## What the page watches

`serve` also keeps the last 512 attempts in memory
([traffic.rs](../../src/proxy/traffic.rs)), since the log cannot tell which
attempts belong to one request. The library numbers each client request, and
holds the record of a refused attempt until it knows whether another target
follows (`Backend::attempted`). `POST /api/proxy/traffic` `{after}` answers the
attempts after that one: `n`, `call` (the request's number), `key` (its name),
`provider`, `model`, `account`, `login`, `outcome`, `movedOn`, `at` (when it
ended) and `ms` (how long it took alone). `outcome` is `ok`, `refused` (4xx,
503 or 529), `failed` or `canceled`. Beside them are `since`, when this run of
`serve` began, `now`, and `rests`, the logins the router's cooldowns hold back
at that moment, each with its model and the milliseconds left.

`at` is the arrival of the client request plus the record's duration, so an
attempt held while the router looked for another target is not told as newer
than it is. The number of attempts is part of `App::fingerprint`, so
`/api/events` wakes the page within two seconds even if the log cannot be
written. A page asks when it wants to, so one that is slow or gone holds
nothing up. Only copying the rows it has not seen, 512 short ones at most,
takes the list's lock. A restart empties the list. It
never holds a key, a token or anything a request said.

## Usage attribution

Each billed attempt retains its selected scoped alias alongside the resolved
provider, model and login. A known client gets a fixed application label.
For session matching the journal carries a digest of the first nonempty
`session_id`, `session-id` or `thread-id` header. Raw headers and arbitrary
user agents stay out of attribution. Older journal readers ignore these fields.
See [forwarding](../../crates/remuda-proxy/src/forward.rs) and
[retry tests](../../crates/remuda-proxy/tests/attempts.rs).

## Sources

- [Prompt cache adapters](../../src/proxy/providers.rs) and [mock cache and usage tests](../../src/proxy/mod.rs)
- [src/proxy/](../../src/proxy/), [src/serve/traffic.rs](../../src/serve/traffic.rs), [its tests](../../src/serve/traffic/tests.rs)
- [Attempts of one request](../../crates/remuda-proxy/tests/attempts.rs)
- [web/src/components/Proxy.tsx](../../web/src/components/Proxy.tsx)
- [HTTPS command](../../src/main.rs), [settings](../../src/proxy/settings.rs) and [CLI tests](../../tests/cli.rs)
- [HTTPS and client URL tests](../../src/serve.rs), [page tests](../../web/src/proxy.test.ts)
- [Visibility checks](../../src/proxy/scoped.rs) and [proxy status tests](../../src/serve.rs) `proxy_login_status_exposes_only_permitted_names_and_deadlines`
- [Remote sign-in](../../src/serve/relogin.rs), [key switch](../../web/src/components/Proxy.tsx) and [key and account tests](../../src/serve.rs) `proxy_relogin_requires_the_same_key_and_account`
