# killi

Fast, tiny, open-source AI coding agent for your terminal. Rust. macOS + Linux.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/timwuhaotian/killi/main/install.sh | sh
```

Installs a verified native binary to `~/.local/bin`; requires Python 3. macOS (arm64/Intel), Linux (x64/arm64).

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

## Trade-offs

- Commands and edits run **without approval prompts**. `/undo` and git are the safety net.
- Tool list stays fixed mid-session; MCP uses one gateway tool.
- macOS/Linux only. No Windows or LSP. Early software.

## Development

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
python3 scripts/eval.py verify
```

[Releasing](RELEASING.md) · [MIT](LICENSE)
