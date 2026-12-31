# Features

| Feature | Doc | Commands |
| --- | --- | --- |
| Import, list and remove | [store-commands.md](store-commands.md) | `import`, `ls`, `rm` |
| Switching | [switching.md](switching.md) | `use`, `signout` |
| Sign-in and same-account renewal | [sign-in.md](sign-in.md) | `login`, `login --on`, the page’s Sign in button |
| Setting up another machine | [another-machine.md](another-machine.md) | `export`, `restore` |
| Token refresh and sign-in warnings | [refresh.md](refresh.md) | `refresh`, the timer, `ls`, `doctor` |
| Desktop pairing and watching other machines | [refresh.md](refresh.md#watched-machines) | `watch`, `watch add`, `watch remove`, the local Status view |
| Names and labels | [names-and-labels.md](names-and-labels.md) | `label`, `rename`, `provider/name` |
| Team seats | [team-seats.md](team-seats.md) | `ls` |
| Project policies, shims and scoped keys | [routing.md](routing.md) | `route`, `run`, `shims`, `serve` |
| Auto mode | [auto-mode.md](auto-mode.md) | `auto`, `serve`, `config.toml` |
| Planned quota resets | [web-page.md](web-page.md#planned-resets) | `reset plan`, `reset list`, `reset cancel`, Quota |
| Keep-warm | [keep-warm.md](keep-warm.md) | `serve`, `auto`, `[warm]` in `config.toml` |
| The local page | [web-page.md](web-page.md) | `serve`, `open`, the service |
| Daily charts, spend breakdowns and proxy requests | [Usage](web-page.md#usage) | The page's Usage view |
| The page from other machines | [web-page.md](web-page.md#remote-access) | `remote`, the page's Remote access view |
| API proxy and self-signed HTTPS for OpenAI, Anthropic and Gemini clients | [proxy.md](proxy.md) | `serve`, `proxy-https`, the page's API proxy card |
| Peer discovery, route ordering and local fallback | [Proxy mesh](proxy.md#proxy-mesh) | [The local mesh editor](web-page.md#proxy-mesh) |
| The log | [log.md](log.md) | `log`, the page's Log |
| The doctor | [doctor.md](doctor.md) | `doctor`, the page's Status |
| Running without switching, and pins | [run.md](run.md) | `run`, `pin`, `shell-init`, `remuda claude <name>` |
| Claude artifacts and the hook | [artifact-hook.md](artifact-hook.md) | `artifact`, `hook artifact`, `help skill`, Claude Code's hooks |
| Completions and self-update | [completions-and-update.md](completions-and-update.md) | `completions`, `--update`, `--check-update` |
