# killi

Fast, tiny, open-source AI coding agent for your terminal. Rust. macOS + Linux + Windows x64 and arm64.

## Install

```sh
brew tap timwuhaotian/killi
brew install killi
```

Or install a verified binary directly with `install.sh`:

```sh
curl -fsSL https://raw.githubusercontent.com/timwuhaotian/killi/main/install.sh | sh
```

Installs a verified native binary to `~/.local/bin`; requires Python 3. macOS (arm64/Intel), Linux (x64/arm64).

On Windows x64 or arm64, install the native binary manually with PowerShell (pick `killi-windows-x64.exe` or `killi-windows-arm64.exe`):

```powershell
$release = Invoke-RestMethod https://api.github.com/repos/timwuhaotian/killi/releases/latest
$asset = $release.assets | Where-Object name -eq 'killi-windows-x64.exe'
$binary = "$env:LOCALAPPDATA\Programs\killi\killi.exe"
New-Item -ItemType Directory -Force (Split-Path $binary) | Out-Null
Invoke-WebRequest $asset.browser_download_url -OutFile "$binary.download"
$digest = (Get-FileHash "$binary.download" -Algorithm SHA256).Hash.ToLowerInvariant()
if ($digest -ne $asset.digest.Replace('sha256:', '')) { throw 'SHA-256 mismatch' }
Move-Item "$binary.download" $binary -Force
$version = (& $binary --version).Trim()
if ($version -ne "killi $($release.tag_name.TrimStart('v'))") { throw 'Unexpected binary version' }
$version
```

Add `$env:LOCALAPPDATA\Programs\killi` to your `PATH`, then run `killi login chatgpt` and `killi`.
`install.sh` supports macOS/Linux; `killi update` also supports Windows.

```sh
cargo install --path crates/killi   # Rust 1.94+
killi login chatgpt                  # or: /provider + API key
killi                                # start
```

## See it work

![killi fixing a failing test in the terminal](docs/screenshot.png)

```text
$ killi "fix the failing slugify test"

  READ  src/lib.rs         42 lines
  RUN   cargo test          FAILED: expected "hello-world", got "Hello World"
  EDIT  src/lib.rs          - let slug = title.replace(' ', "_");
                              + let slug = title.to_lowercase().replace(' ', "-");
  RUN   cargo test          12 passed
  DONE  4 tools · 1,284 tokens · 83% cached

  fix the empty-title case next _
```

```text
$ killi

  /plan      research first; block edits until approved
  /swarm     split work across parallel subagents
  @file      attach workspace files
  /undo      restore files after a turn
  /help      all commands
```

## Why killi

```text
8.8–11.5 MB binary     no runtime
<10 ms startup         ~18 MB memory per prompt
~2,900 tokens          system prompt + all tools
5.6× fewer tokens      same capability tasks as Kimi Code
70–90% cached          stable prompt + append-only history
```

Any OpenAI-compatible, Anthropic-compatible or OpenAI Responses model, including ChatGPT subscriptions.

- **Cache first:** fixed system prompt and tools; append-only history.
- **Full agent kit:** subagents/swarms, plan mode, MCP, skills, hooks, `AGENTS.md`, memory, background tasks, undo.
- **Session-aware:** list, ask and message other running killi sessions.
- **Yours:** resumable logs, `/undo`, MIT licensed.

[Benchmarks + measurements](docs/bench.json) · [Design](docs/decisions.md) · [Capability tests](docs/eval.md)

## Skydive (macOS 14+)

`/skydive` opens a floating panel in **Text** mode. Type an instruction and press Return. Switch to **Audio** to dictate, or back to **Text** to turn off the mic. Send another instruction to steer a running task.

- `/skydive default audio` or `/skydive default text` saves how the panel opens next time, without starting it. The setting is `[ui] skydive_input` in `~/.killi/config.toml`.
- `/skydive text`, `/skydive audio` or `/skydive audio zh-CN` selects an input for this session only. `/skydive zh-CN` still works.
- **Stop** or **Esc twice** interrupts the task. **×** or `/skydive` closes the panel and revokes app control. `/undo` cannot undo desktop actions.

Choose an image-capable model with `/model`. While the panel is active, Skydive uses that model without automatic advisor or backup calls. Allow Screen Recording and Accessibility for your terminal in System Settings. Skydive sends front-window captures to the model on demand, not as live video. Captures stay out of session history; instructions and actions do not. Audio uses Apple speech recognition, on-device when available. If speech is unavailable, the panel falls back to Text.

## Worker models

Fresh subagents and swarms inherit the parent’s model and effort by default. To override either,
set these optional keys at the top of `~/.killi/config.toml`, before any table:

```toml
worker_model = "provider/model"
worker_effort = "low"
```

Use a configured, tool-capable alias and an effort it supports. With only `worker_model`, killi
uses that model’s default effort. Its provider receives the worker’s instructions, task and tool
results. Forks keep the parent’s model, effort and conversation. `/reload` applies changes to new workers.

## Trade-offs

- Commands and edits run **without approval prompts**. `/undo` and git are the safety net.
- Tool list stays fixed mid-session; MCP uses one gateway tool.
- No LSP. Windows has no shell installer. Early software.
- macOS/Linux commands use Bash and report earlier failing pipeline stages; Windows commands use
  `cmd.exe` and report only the final stage's status, so earlier failures can be missed.

## Development

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
python3 scripts/eval.py verify
```

[Releasing](RELEASING.md) · [MIT](LICENSE)
