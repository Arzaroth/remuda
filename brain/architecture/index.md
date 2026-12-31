# Architecture

| Doc | Covers |
| --- | --- |
| [overview.md](overview.md) | The modules and how a command flows through them |
| [macos.md](macos.md) | What differs on a Mac: Keychain logins, LaunchAgents, processes, the browser, Local Network privacy, the release |
| [store.md](store.md) | The credential store on disk, its lock, planned resets and the TokenGauge contract |
| [providers.md](providers.md) | The `Provider` trait, each CLI and its OAuth details, and the API key providers and where their keys live |
| [config.md](config.md) | `config.toml`: auto mode's settings, their checks, writes that keep comments |
| [web.md](web.md) | `remuda serve` and `open`: the listener, its guards, remote access, the API the page calls, the service |
| [proxy.md](proxy.md) | The API proxy, translation for OpenAI, Anthropic and Gemini clients, HTTPS, certificate pinning, key checks, routing, renewal on expiry, sign-in status and remote sign-in |
| [One-hop dispatch](proxy.md#one-hop-dispatch) | Mesh authorization, peer discovery, streaming and fallback before execution |
| [distribution.md](distribution.md) | Release workflow, installer, refresh timer, serve service, self-update |
| [testing.md](testing.md) | How the suite stays off the network and off real logins |
