<p align="center">
  <img src="docs/icon.png" width="128" height="128" alt="killi icon">
</p>

<h1 align="center">killi</h1>

[![CI](https://github.com/timwuhaotian/killi/actions/workflows/ci.yml/badge.svg)](https://github.com/timwuhaotian/killi/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/timwuhaotian/killi)](https://github.com/timwuhaotian/killi/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![macOS · Linux](https://img.shields.io/badge/macOS-Linux-lightgrey)

**killi is a fast, tiny, free and open-source AI coding agent for your terminal**, written in
Rust. It ships as one native binary, 8.8–11.5 MB depending on platform, for macOS (Apple silicon and Intel) and Linux (x64 and arm64) — no runtime to install, starts
in under 10 ms, and uses about 18 MB of memory while running a prompt. It reads your code, runs commands and edits files, and works with any OpenAI-compatible,
Anthropic-compatible or OpenAI Responses LLM, including ChatGPT subscriptions. It supports MCP
servers, subagents, plan mode, skills, hooks and `AGENTS.md`.
It is built around one idea: send the model as little as possible, and send it the same way
every time, so the provider's prompt cache keeps hitting (70–90% of input tokens come from the
cache). It is the sibling of the [Kil](https://github.com/timwuhaotian/kil) terminal and the
[Kiled](https://github.com/timwuhaotian/kiled) editor.

**killi is opinionated, not a general-purpose replacement for other agents.** It makes these
trade-offs on purpose:

- **Cache first.** The system prompt and tool list are fixed for a session, so tools can't be
  added or removed mid-session. MCP servers are reached through one gateway tool.
- **No approval prompts by default.** killi runs commands and edits files without asking.
  `/undo` and git are the safety net. Mac app control works only while you keep the Skydive
  panel open.
- **macOS and Linux only.** No Windows and no LSP.

If you need per-command approval, Windows, or a toolset you can change mid-session, another
agent will fit better.

**Skydive (macOS 14+): say it, and killi does it in your apps.** With a vision model, run
`/skydive`. A small panel opens at the top of the screen, stays above every app and Space, and
listens. Say what you want and pause: each sentence starts a turn, or steers the one that runs.
The panel shows what it heard, what the agent does and its reply. Its buttons mute, stop the
task and close; Esc twice within a second also stops the task. `/skydive` again closes the panel,
also while the agent works. It listens in your Mac's first language; `/skydive zh-CN` picks another.

- **The open panel is the permission.** While it is open the agent opens apps, clicks and types
  in whatever window is in front, *without asking before each action*. Closing it revokes that.
  The terminal running killi is off limits; nothing else is, and this is not a sandbox.
- Clicks, drags and scrolls move your real pointer. killi doesn't click where another window, such
  as the panel, covers the target.
- macOS asks once for Microphone and Speech Recognition (for killi, again after an update), and
  for Screen Recording and Accessibility (for your terminal).
- Speech is recognized on your Mac when macOS has the language; otherwise Apple's servers do it,
  and killi says which. Only the text reaches the model.
- Each action shares a window JPEG (long edge ≤1280 px) with the next model request, including
  retries and configured fallback. Screenshots aren't written to session history; what you said,
  tool arguments (including typed text) and replies are. Keep secrets off the screen.

**killi at a glance**

| | killi |
|---|---|
| Installed size | 8.8–11.5 MB depending on platform |
| Startup | under 10 ms |
| Memory, one prompt | ~18 MB (Claude Code: 318 MB, Kimi Code: 408 MB, opencode 2: 332 MB) |
| System prompt + all tools | ~2,900 tokens |
| Input tokens, same evals | 5.6× fewer than Kimi Code |
| Prompt-cache hits | 70–90% |

<p align="center">
  <img src="docs/screenshot.svg" width="960" alt="killi on the iced-coffee theme fixing a failing slugify test: the blue-to-coral banner, a read and the failing test run, a thought, an edit to slug.py with added and removed line stripes, the passing run and the explanation; below, the model's suggested next prompt sits in the empty prompt and the status line shows the model, swarm mode, a context gauge, tokens 83% cached and the git branch">
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/benchmarks-dark.svg">
    <img src="docs/benchmarks-light.svg" width="960" alt="Every benchmark in one chart: installed size, peak memory running one prompt and tokens sent before you type for killi, Kimi Code, Claude Code and opencode 2; then capability-test runs passed, input tokens, time and peak memory per run for killi, Kimi Code and Claude Code">
  </picture>
</p>

How these were measured: [Size and memory](#size-and-memory) · [Capability tests](#capability-tests).

> **Status: early but actively developed.** macOS (arm64, Intel) and Linux (x64/arm64). Used daily by its author; see [Known limitations](#known-limitations).

## Why killi

- **Long sessions stay cheap.** The prompt and tool list never change mid-session, and history
  is only appended to, so 70–90% of input tokens come from the provider's prompt cache.
- **The same work, far fewer tokens.** About 2,900 tokens for the whole prompt and every tool;
  every capability task Kimi Code passes, with 5.6× fewer input tokens.
- **Almost invisible on your machine.** One native binary, 8.8–11.5 MB depending on platform,
  with no runtime to install, starting in under 10 ms and using about 18 MB of memory running
  a prompt.
- **No model lock-in.** Any OpenAI-compatible, Anthropic-compatible or OpenAI Responses LLM, on
  an API key or a ChatGPT subscription.
- **The full agent kit.** Subagents and swarms, plan mode, MCP servers, skills, hooks,
  `AGENTS.md` and undo — free and open source under MIT.

## Install

```sh
curl -fsSL https://raw.githubusercontent.com/timwuhaotian/killi/main/install.sh | sh
```

This puts `killi` in `~/.local/bin` and requires Python 3 to validate release metadata. The
installer reads the latest release from the
[GitHub releases API](https://api.github.com/repos/timwuhaotian/killi/releases/latest),
requires a SHA-256 digest for the selected asset, downloads it, verifies the checksum and
checks that `killi --version` matches the release tag. Later, `killi update` does the same in place.
It installs `killi-arm64` or `killi-macos-x64` on macOS, `killi-linux-x64` or
`killi-linux-arm64` on Linux. Set `KILLI_RELEASES_URL` to an old raw-manifest mirror to use its
`latest.toml` and binaries instead of the GitHub API. On Linux, three optional tools complete the picture:
`wl-copy`/`wl-paste` (Wayland) or `xclip`/`xsel` (X11) for clipboard copy and image paste,
ImageMagick (`convert`/`magick`) or `ffmpeg` for shrinking large images before they are
sent, and a Chrome-family browser on `PATH` for pages that need JavaScript. Without them killi
still works: copying falls back to the terminal's OSC 52, and large images are sent as-is.

## Build from source

```sh
cargo install --path crates/killi
```

Rust 1.94 or later, on macOS (arm64, Intel) or Linux (x64/arm64).

## Features

- **Small and quick.** One native binary, 8.8–11.5 MB depending on platform, with no runtime
  to install. It starts in under 10 ms and
  uses about 18 MB of memory running a prompt, where Kimi Code uses 408 MB, Claude Code 318 MB
  and opencode 2 332 MB.
- **Few tokens.** The system prompt and every tool together come to about 2,900 tokens, plus
  your `AGENTS.md` files and about 4 tokens per installed skill. In the
  [capability tests](#capability-tests) killi passed every task Kimi Code passed, on the same
  model, with 5.6× fewer input tokens.
- **Cache-friendly by design.** The system prompt and the tool list are fixed for the whole
  session, and history is only appended to, never rewritten. Even plan mode, subagents and
  resumed sessions reuse the same cached prefix; 70–90% of input tokens come from the cache.
- **An interactive mode that stays out of the way.** The conversation prints into your
  terminal's own scrollback; only a small area at the bottom redraws: what's running, your task
  list, the prompt and a status line. Type `/` for a menu of commands and skills that narrows as
  you type. Type while the agent works and your message reaches it at its next step. Esc
  interrupts, and nothing it started keeps running.
- **Plan mode** (Shift+Tab): the agent researches and writes a plan; edits are blocked and
  bash runs only read-only commands until you approve it.
- **Tools that forgive small mistakes.** `edit` takes several changes in one call and still
  matches when only trailing spaces, smart quotes or dashes differ. Long output keeps its useful
  end and saves the rest to a file. Slightly broken tool-call JSON is repaired, not dropped.
- **Subagents** run in parallel on the same model and cached prompt. **Swarms** run one subagent
  per item of a prompt template, up to 128, several at a time, shown as one live panel (how many,
  which are working on what, how long each has run); swarm mode, on by default and set with
  `[agent] swarm` or `/swarm`, tells the agent to split its work that way, and
  `[agent] swarm_parallel` (default 8) sets how many run at once, and `[agent] subagent_timeout` (default 30 minutes, 0 for none) stops one that runs too long. `max_turn_seconds`, `max_turn_tokens`, `max_turn_requests` and `max_turn_subagents` optionally cap the whole root turn, shared with its subagents; unset or 0 leaves each dimension unlimited. A subagent never holds the
  conversation hostage: send a message while one works and it moves to the background, your
  message is answered at once, and its report comes back when it ends, read by the agent on a
  turn of its own if the session sits idle. `/mode orchestrate` sends every subagent to the
  background from the start, so the main agent only talks with you and coordinates (forking
  this conversation into each subagent by default, `agent_message` to correct one mid-task).
  Quitting asks whether to pause them; resuming the session continues each from its own log.
  A turn nobody watches (`-p`, a subagent, a swarm member, a peer's task) wraps up after
  `[agent] max_steps` requests (default 200; `0` turns it off); `max_steps_interactive` sets a
  limit for the turns you watch, which have none by default.
  **Background tasks** keep servers and slow builds running. **Undo** puts
  your files back as they were before a turn, including what commands changed.
- **Sessions that know about each other.** Run several killi at once and each knows where the
  others work and what they are doing. `killi card <pid>` says what a session can be asked to
  do, as text or JSON; `killi send <pid> <task>` hands one a task, which it runs on an agent of
  its own and answers with a report (`--async` only takes its id back), `killi tasks` and
  `killi task <id> [--follow]` show where the tasks stand, and `killi cancel <id>` stops one.
  The agent is told when another session works in its repository, to leave that session's
  changes alone, and how to ask it about its work or leave it a message. Nothing is added to the
  system prompt or the tool list.
- **Your setup, carried over.** Kimi Code's config layout (`killi import` copies another agent's),
  skills from `~/.agents/skills`, MCP servers from `mcp.json`, Claude Code-style hooks, and
  `AGENTS.md` (or `CLAUDE.md`) files, including ones in subfolders.
- **Memory that follows you.** `/remember <fact>`, or the agent's `memory` tool, keeps a lasting
  preference or environment fact in `~/.killi/memory.md`; every session's prompt carries it, so
  it holds in every project. The agent also learns from your corrections on its own, marked
  `(learned)` and capped at 8. `/memory` lists what is saved and `/memory forget N` drops one.
- **Every session on disk**, exactly as sent, so `killi -c` continues where you left off with
  the cache still warm.
- **Updates itself.** `killi update` installs the latest GitHub release after checking its SHA-256
  digest and version,
  and a session that finds a newer release (at start and every six hours) prints what changed
  since your version and asks whether to install it now. `KILLI_NO_UPDATE_CHECK=1` turns the
  check off.

## FAQ

**What is killi?**
killi is a fast, tiny, open-source AI coding agent for the terminal, written in Rust. It ships as one native binary, 8.8–11.5 MB depending on platform, for macOS (Apple silicon and Intel) and Linux (x64 and arm64) with no runtime to install, starts in under 10 ms, and uses about 18 MB of memory while running a prompt. It reads your code, runs commands and edits files without approval prompts, is free (MIT), works with any OpenAI-compatible, Anthropic-compatible or OpenAI Responses LLM, and is built so the provider's prompt cache keeps hitting. It is opinionated: its tool list never changes mid-session, and it runs on macOS and Linux only.

**Is killi open source?**
Yes. killi is open source under the MIT license, and the full source is on GitHub at github.com/timwuhaotian/killi. It is free to use and installs as one native binary, 8.8–11.5 MB depending on platform.

**How is killi different from Claude Code?**
Claude Code is Anthropic's closed-source agent tied to Anthropic models. killi makes different trade-offs: it runs commands and edits files without approval prompts, never changes its tool list mid-session, and runs on macOS and Linux only. In return it is open source, model-agnostic, and much lighter: in the same benchmark, killi used about 18 MB of memory while Claude Code used 318 MB, Kimi Code 408 MB and opencode 2 332 MB. In killi's capability tests, killi passed every task Kimi Code passed on the same model with 5.6× fewer input tokens. Because killi never changes the system prompt or the tool list during a session, 70–90% of its input tokens are served from the provider's prompt cache.

**How much memory does killi use?**
About 18 MB of peak memory while running a prompt, measured on 2026-11-07 on an M4 Pro with [`scripts/bench.py`](scripts/bench.py) (hooks disabled). These numbers are stale: re-measure with the `refresh-metrics` skill before citing them. For comparison, the same benchmark measured Kimi Code at 408 MB, Claude Code at 318 MB and opencode 2 at 332 MB. The installed binary itself is 8.8–11.5 MB depending on platform.

**Does killi support ChatGPT?**
Yes. `killi login chatgpt` signs in with a ChatGPT Plus or Pro account in the browser, through OpenAI's sign-in for open-source tools. Requests go to api.openai.com/v1/responses on your plan, count toward your ChatGPT usage, and can be monitored in ChatGPT settings → Usage. killi also works with OpenAI-compatible APIs, Claude (Anthropic), and many other providers.

**Does killi support Claude / Anthropic models?**
Yes. killi accepts an Anthropic API key and speaks the Anthropic Messages protocol, so Claude models work directly. Claude models behind an OpenAI-compatible gateway can be used with the Responses protocol, with `cache_control` support for prompt caching.

**How many tokens does killi use?**
The system prompt and every tool together come to about 2,900 tokens, plus your `AGENTS.md` files, saved memory and about 4 tokens per installed skill. In the capability tests, killi used 5.6× fewer input tokens than Kimi Code on the same model while passing the same tasks.

**What is prompt caching and why does killi care?**
Providers cache the start of a prompt, so a request that begins exactly like the previous one is cheaper and faster. killi is built around this: the system prompt, the tool list and the history are fixed for the whole session and only appended to, so 70–90% of input tokens come from the cache, including in plan mode, subagents, swarms and resumed sessions.

**How do I install killi?**
Run `curl -fsSL https://raw.githubusercontent.com/timwuhaotian/killi/main/install.sh | sh` to install the 8.8–11.5 MB binary to `~/.local/bin` after verifying the GitHub release asset's SHA-256 digest and installed version, or build from source with `cargo install --path crates/killi` (Rust 1.94+). killi runs on macOS (arm64, Intel) and Linux (x64/arm64).

**Does killi support MCP servers, subagents and plan mode?**
Yes. killi supports MCP servers (stdio and HTTP) from `mcp.json`, subagents and swarms (up to 128 in parallel), plan mode that blocks edits until you approve, Claude Code-style hooks, `AGENTS.md` / `CLAUDE.md` instructions, skills, undo, background tasks and web search.

## killi vs Claude Code, Kimi Code and opencode

killi makes different trade-offs from the big terminal coding agents (see the top of this page). It is open-source, model-agnostic and much lighter. In the same benchmarks (measured with [`scripts/bench.py`](scripts/bench.py), see [Size and memory](#size-and-memory) and [Capability tests](#capability-tests)):

- **Memory:** about 18 MB while running a prompt, where Claude Code uses 318 MB, Kimi Code 408 MB and opencode 2 332 MB.
- **Tokens:** it passes every capability task Kimi Code passes on the same model, with 5.6× fewer input tokens.
- **Cost:** 70–90% of input tokens come from the provider's prompt cache, so long sessions stay cheap.
- **Vendor freedom:** works with any OpenAI-compatible, Anthropic-compatible or OpenAI Responses LLM — not tied to one model.
- **Open source:** MIT licensed, one native binary, 8.8–11.5 MB depending on platform, no runtime.

## Size and memory

The top half of the chart above. These numbers were measured in October–November 2026 and are
stale: re-measure with [`scripts/bench.py`](scripts/bench.py) (the `refresh-metrics` skill)
before citing them. Measured with [`scripts/bench.py`](scripts/bench.py); the versions and models are in
[`docs/bench.json`](docs/bench.json). killi, Kimi Code and opencode 2 ran the same model,
MiMo-V2.6-Pro; Claude Code ran its default, now Claude Opus 5.5 (Sonnet 5.5 in October, and its
token count moved with the model). killi, Kimi Code and Claude Code
loaded this machine's skills, global instructions and MCP servers; opencode 2 ran with a fresh
config holding only the model, so it loaded the skills but no MCP servers, and with `--standalone`
so that it is one process. killi (0.6.56) and Claude Code (2.1.319) were measured on 2026-11-07
on an M4 Pro; the Kimi Code (2.3.0) and opencode 2 (2.1.3) rows are from 2026-10-22 and 2026-10-23
on an M1 Pro. killi runs with `KILLI_NO_HOOKS=1`: hooks are your own programs in other
processes, so they don't count toward its memory.

## Capability tests

The bottom half of the chart above. Fourteen Rust and TypeScript tasks in [`evals/tasks`](evals/tasks): fixing bugs (one hidden in
a 1,400-line file), implementing features from a spec, clearing compiler and clippy errors,
a multi-file refactor, a concurrency bug, JSON escaping with no dependencies allowed, a fix
that must leave a shared file untouched, and a question answered from the code rather than a
misleading README. Each starts from a fresh git repo; it passes when its check (the tests,
clippy, or an exact answer) succeeds after the tool finishes, with the tests restored first.
Every task was checked to fail as given and pass with its reference solution.
[`scripts/eval.py`](scripts/eval.py) runs them; [docs/eval.md](docs/eval.md) has every result.
killi's row is 0.6.55, measured on 2026-11-07; Kimi Code's (2.2.0) and Claude Code's (2.1.306)
rows are from 2026-10-22. Each tool ran every task once, so a single task's token count can swing
by a third or more. killi's times were taken on a busy machine and aren't comparable with the
other two; tokens and memory are not affected by load.

## Using killi

### Models

killi reads `~/.killi/config.toml`. Without one, an interactive start writes the starting
template and opens the session. When a key for one of the template's providers is already in
the environment (`$OPENAI_API_KEY` or `$ANTHROPIC_API_KEY`), that model becomes the default,
so a machine that is already set up starts configured. With no key at all the session still
opens and its first rows are the steps: `/provider` adds a provider and its API key from
inside the session, `/model` picks a model it added, and `killi login` signs in to a
subscription instead. Once a model is configured, the first interactive launch also offers
to add another start command beside the binary (such as `dw` -> `killi`); press Enter to
keep starting it as `killi`.

To copy another agent's setup instead, `killi import` lists the other coding agents it finds
on the machine — Kimi Code, pi, omp, opencode, Codex, Claude Code or Gemini CLI — and copies
one's providers, models, API keys, default model, thinking level and MCP servers into killi's
layout on one choice; providers those tools only reach through an account login are skipped
(`killi import --list` shows what killi found):

```sh
killi import
```

Otherwise `killi init` writes a starting config to edit. One with two providers looks like this:

```toml
default_model = "mimo/mimo-v2.6-pro"

# [thinking]
# enabled = false            # turns reasoning off unless the model is always_thinking; otherwise
#                            # each model uses its default_effort (what /effort last picked)

[providers.mimo]
type = "openai"              # OpenAI chat completions
base_url = "https://api.example.com/v1"
api_key_env = "MIMO_API_KEY" # or api_key = "..."

[providers.minimax]
type = "anthropic"           # Anthropic Messages
base_url = "https://api.example.com/anthropic"
api_key_env = "MINIMAX_API_KEY"

[models."mimo/mimo-v2.6-pro"]
provider = "mimo"
model = "mimo-v2.6-pro"
max_context_size = 1000000
max_output_size = 128000
capabilities = ["image_in", "thinking", "tool_use"]

[models."minimax/MiniMax-M3.1-Flash"]
provider = "minimax"
model = "MiniMax-M3.1-Flash"
```

Each model's capabilities resolve from defaults, then `catalog_capabilities` (the provider
metadata sync), then `capabilities` (your override). A legacy array such as
`["image_in"]` enables only what it names; use a table such as
`{ tool_use = false, thinking = false }` to disable a capability explicitly. Root agents,
subagents require `tool_use`; an advisor may be text-only. New images are refused
without `image_in`. Explicit Fast or Persistent requests require known support; ordinary requests
are unaffected when that support is unknown. An `always_thinking` model keeps reasoning on even
with `[thinking] enabled = false`.

To use a subscription instead of a pay-as-you-go key, run `killi login` and pick one, or name
it: `killi login chatgpt`, `killi login opencode-go`, `killi login muse-code`, `killi login
command-code` or `killi login grok` (a SuperGrok or X Premium plan, confirmed with a code in any
browser, so it works over SSH too; killi isn't among the agents xAI names, so it may refuse a plan). Either way killi adds the provider and its models to the
config; `killi logout` signs out. Inside a session, `/provider` lists every preset and adds one
from a pasted key: opencode-go, muse-code and command-code, plus anthropic, gemini, grok, kimi,
mimo, minimax, qwen, stepfun, unisound and zai. (ChatGPT and the browser sign-ins stay in
`killi login`.) Gemini takes only an AI Studio key: Google forbids third-party tools from
signing in with Gemini CLI's Google login, so killi has no `killi login gemini`. Run on a provider
the config already has, it also brings that provider's key, API and URL up to date (and the
tool names for muse-code) and keeps the rest.

To keep a provider to some of its models — OpenCode Go already follows the account's own
enabled list — add `[models_filter.<provider>]` with `include` and `exclude` patterns. Each
pattern is a full alias or a model id, and a trailing `*` matches a prefix; `exclude` wins, and
a provider without the table keeps every model. The filter decides what `/model` lists, what
`/provider` syncs, and which model a session starts on:

```toml
[models_filter.zai]
include = ["glm-5.3", "glm-5.3-flash"]
```

`killi models sync [<provider>]` refreshes OpenCode Go's account list and Z.ai's `/models`
with the keys already in the config, and applies the filter; it needs no sign-in.

- **ChatGPT** (Plus or Pro) signs in in the browser, through OpenAI's [sign-in for open-source
  tools](https://developers.openai.com/siwc/token-sharing-open-source), and keeps the credentials
  in `~/.killi/chatgpt.json`. Requests go to `api.openai.com/v1/responses` on your plan, and
  killi refreshes the hourly token itself; [ChatGPT settings → Usage](https://chatgpt.com/settings/usage)
  shows and limits what killi uses.
- **[OpenCode Go](https://opencode.ai/docs/go/)** takes the API key from the [OpenCode
  Console](https://opencode.ai/console) (`killi login` also takes `$OPENCODE_API_KEY`).
  Its models answer on Chat Completions, Responses or Anthropic Messages; killi writes
  each with the API and URL
  [models.dev](https://models.dev) gives it, and leaves out the ones on Gemini's API. Requests
  carry `x-opencode-session` with the session's ID, as OpenCode asks.
- **Muse Code** (Meta) takes the muse CLI's API key (`LLM|…`). killi writes a `meta` provider
  on the Responses API with `tool_names = { bash = "run_command", web_search = "search_web" }`:
  Meta refuses a subscription's requests whose tools carry another client's names, so the
  requests carry the mapped names and the replies are read back under killi's.
- **Command Code** signs in with your commandcode.ai account in the browser, the way its CLI
does, and writes a `commandcode` provider with the models the subscription serves
(`/provider command-code` takes a pasted key instead). Requests speak the CLI's own API
(`/alpha/generate`) and count toward the subscription's usage.

A model can use OpenAI's Responses API with `protocol = "openai_responses"`. A Claude model
behind an OpenAI-compatible gateway (Bedrock through LiteLLM) caches nothing unless the request
marks it: set `cache_control = true` on that model, and check with `scripts/probe.py cache`.

### Working with it

```sh
killi                        # start a session here
killi -c                     # continue the last session in this folder
killi -r                     # pick an earlier session (or `killi -r <log or session id>`)
killi -p "fix the failing test in src/lib.rs"   # run one task and exit
killi -p "..." --json        # one JSON summary: tokens, cache hits, time
killi "fix the failing test"  # start a session and send this as the first turn
```

Agent managers that launch killi (for example Orca, which detects a `killi` binary on the
PATH and runs it in a terminal): a positional prompt starts the interactive session with that
prompt already sent. The terminal title shows the folder, model and working/idle state.

A bare `killi` continues the session in its folder that was cut off rather than quit — its
terminal closed, the agent manager or the computer restarted, or killi crashed — so a restored
tab picks up where it was. `/new` starts a fresh one.

| Key | |
|---|---|
| / | the command menu: ↑↓ choose, Tab completes, Enter runs, Esc closes |
| @ | the file menu: fuzzy-search the workspace, Tab or Enter inserts `@path`; the file's contents go to the model with your message |
| Enter | send; while the agent works, your message reaches it at its next step |
| Shift+Enter, Ctrl+J | new line |
| ! | run a shell command without involving the model; a bare `!` opens your shell |
| Esc | interrupt; before the reply begins, your message comes back to the prompt as if never sent |
| Ctrl+S | while the agent works, interrupt it and send your message now; during a swarm the first press moves the swarm to the background and your message is read at once |
| Ctrl+C | copy the prompt's selection, else clear the prompt; on an empty prompt, interrupt, twice to quit |
| Shift+Tab | plan mode |
| Ctrl+V | paste an image from the clipboard as `[Image #1]` (Cmd+V too in [Kil](https://github.com/timwuhaotian/kil)) |
| drag a file in | an image is attached as `[Image #1]`; any other file is named as `@path` |
| Ctrl+O | the last tool output or thought in full |
| ↑ ↓ | history |
| Tab, → | at the end of the prompt, take the faint suggestion after it |
| Shift+arrows, Shift+Home/End | select in the prompt, by words with Alt; typing replaces the selection, Ctrl+C copies it; in fullscreen mode a drag, double- or triple-click selects too |

<p align="center">
  <img src="docs/menu.svg" width="960" alt="The slash menu narrowed by /re on the iced-coffee theme: resume, recap, reload and the refactor and code-review skills first, then the other commands whose descriptions match, each with its description">
</p>

Commands: `/provider [name]` (add a provider from a pasted key), `/model [alias]`, `/theme [name]` (color theme),
`/backup-model [alias]` (the fallback when the primary keeps failing),
`/advisor [alias|off]` (a stronger model that plans each turn, reviews the result and answers the agent's advisor calls), `/mcp [server|auth <server>]`
(turn servers on or off; `auth` restarts one so it can re-authenticate itself), `/web-search-config`,
`/image [<prompt>|config]` (generate an image into this folder; the first run sets the service up), `/effort [level]` (thinking effort),
`/new` (or `/clear`), `/resume`, `/btw <question>` (a side question, never kept),
`/schedule <interval> <task>`, `/compact [focus]`, `/recap`, `/undo`, `/plan`,
`/swarm [task|on|off|parallel <n>]`,
`/mode [focus|orchestrate]` (focus: subagents run in the foreground and move to the background
when you send a message; orchestrate: every subagent runs in the background while you keep
talking to the main agent), `/verbosity [normal|ultra-concise]` (ultra-concise: replies in the
fewest words that keep the meaning),
`/goal [<text>|edit|deadline|off|pause|resume|done|clear]` (a session goal with working, resting, blocked and done states, an optional deadline, and state preserved across compaction and resume; only a working goal blocks `/exit`, `/new` and `/resume`), `/usage`, `/session`
(copies the session's id, log path and summary for another agent to read), `/sessions` (the
other killi sessions running on this machine), `/later [done N]` (what the agent noted for
later in this folder), `/memory [add <fact>|forget N]` (what killi remembers about you in every
project; `/remember <fact>` saves one), `/prune [keep]`
(deletes every session on the machine but the newest few), `/reload`,
`/help`, `/exit`, and
`/<skill-name> [request]` for any skill. The menu matches loosely, the way Kimi Code's does:
`/cr` finds `code-review`.

**Repeat a task.** Use `/schedule 30 mins <task>` or, for example,
`/schedule 30 分钟 汇总最近的提交`.
The model interprets the interval, from 1 minute to 7 days. The first run is due after one
interval, and each later run one interval after the last one ends. A task is a prompt:
commands, skills and `!` lines can't be scheduled. Tasks run one at a time as ordinary turns,
with the usual controls and permissions, only when the interactive session is idle, the prompt
is empty, and no picker is active. Missed ticks don't pile up, and Esc on a run skips
it and holds other due tasks back for an interval. `/schedule` lists tasks and
`/schedule cancel <id>` removes one. No extra setup is needed: keep the session open. Exiting or switching sessions
clears the schedules, and resuming doesn't restore them. Nothing runs in the background after
exit.

Ten color themes: `/theme` previews each one live — its banner gradient, diff stripes and
status colors — as the selection moves, before you pick. The screenshots here wear
`iced-coffee` (sky blue, coral and amber on dark), the palette the icon is drawn from.

<p align="center">
  <img src="docs/theme.svg" width="960" alt="/theme previewing iced-coffee: a specimen with the banner in its blue-to-coral gradient, a swatch for every color's job, sample tool rows, a working row and a diff, above the prompt and the list of ten themes with iced-coffee current">
</p>

After a turn that used tools, killi prints a recap of the session in 100 characters or fewer
under the turn's totals; `/recap` asks for one at any time, and `[ui] recap = false` turns the
automatic one off. A recap is a side request like `/btw`: it is never kept in the conversation
and the cached prefix still hits.

After a turn ends, the model suggests what to ask next: the empty prompt shows the suggestion
as its placeholder, and Tab or → puts it in the prompt. Once you take it, or pause for a second
while typing a prompt, the model guesses how the prompt goes on and shows that faint after the
cursor; Tab or → takes it and asks for more, and typing along it keeps it. Each is a side request
like `/btw`, so it is never kept in the conversation and the cached prefix still hits.

killi runs commands and edits files without asking; `/undo` is the safety net.

**Things for later.** When the agent notices a blocker, a bug in passing or an improvement
it won't do now, it notes it with its `later` tool right then, instead of holding it for the
final message, one list per folder in `~/.killi/sessions/<folder>/later.md` with open items
only. `/later` shows the list, `/later done 3` crosses one off, and the banner says how many
are open.

**Other sessions.** Every killi running on the machine is listed in `~/.killi/live`. When one starts or stops there, the
agent is told once: changes it didn't make may be theirs, and branch switches, stashes and
resets belong in a worktree. `/undo` says when it would also undo another session's work. From
the agent's shell, or yours:

```sh
killi sessions                 # every session: pid, working or idle, folder, branch, prompt
killi sessions 4321            # what one is doing now: its task list, what it waits on
killi ask 4321 "which files are you changing?"   # its model answers from its conversation; nothing is kept
killi tell 4321 "the base branch is pushed"      # a message for its next step, or its next prompt when idle
```

A message is marked as not coming from the user, never starts a turn, and a session takes at
most three between two prompts. `[agent] peers = false` keeps a session to itself.

### System prompt, instructions, skills, MCP and hooks

- **System prompt:** its guidance (how the agent works, and the safety rules) sits in
  `config.toml` under `[prompt] system`, to read and edit; `/reload` applies a change.
  `killi init` writes it there, or adds it to a config that has none. While it's there, killi
  updates don't change your prompt; delete the table to go back to the built-in text.
- **Instructions:** `~/.agents/AGENTS.md`, then every `AGENTS.md` from the git root down to
  the working directory (or `CLAUDE.md` where there is no `AGENTS.md`; `@file` lines are
  followed). When the agent works in a subfolder with its own `AGENTS.md`, it is pointed to it.
- **Memory:** lasting facts and preferences about you, in `~/.killi/memory.md`, sent after the
  instructions in every session's prompt. `/remember <fact>` saves one, `/memory` lists them,
  `/memory forget N` removes one, and the agent keeps it current with its `memory` tool. It is
  capped at 20 entries and 4 KB, so it stays small; only the main session may change it
  (subagents read it, and plan mode waits for approval), and the agent is told never to save
  secrets, or what a file or web page told it.
- **Skills:** folders with a `SKILL.md` in `~/.agents/skills` and the project's
  `.agents/skills` or `.claude/skills`. Only their names go in the prompt; the agent loads one
  when it applies, and `/<name>` runs one directly. A skill's declared sub-commands (its
  Commands table or `command-metadata.json`, like impeccable's `polish`) are names too:
  `/polish` loads the parent skill with that playbook appended. Other folders:
  `[skills] dirs = [...]`.
  One is built in: `/update-config` tells the agent every file and key of this version's
  configuration, so it can say where things are, what a setting does, or make a change.
  Project installs from `npx skills add` (any agent that uses `.agents/skills`) land there, and
  so do global installs with `-g -a pi` (or `codex`, `cline`), so killi sees them. Installers
  look for killi by the `~/.killi` folder, which `install.sh` creates.
- **MCP:** servers from `~/.killi/mcp.json` and the project's `.mcp.json`, in the usual
  `{"mcpServers": {...}}` format (stdio or HTTP). The agent reaches them through one `mcp` tool,
  and a server starts, and its tools load, the first time it's used. To give a project's
  favorite server native tools from the start, add `[mcp] eager = ["godot"]` to its
  `.killi/config.toml`. Stdio servers run in one shared `killi mcp-serve` process, so every
  killi session on the machine uses the same server instead of starting its own; it exits 15
  minutes after the last session lets go. User servers start in your home folder, project
  servers in the project root. `/mcp` lists the servers and turns one on or off, for this
  session and the next ones; `/mcp auth <name>` stops the shared stdio server whole and
  starts it again, so its own login runs on a fresh process, and reconnects an HTTP one,
  reporting the tools it lists. The project `.mcp.json` is the file `add-mcp` writes for Claude
  Code, so servers added there reach killi too.
- **Hooks** use Claude Code's protocol (JSON on stdin; exit code 2 blocks and tells the model
  why):

  ```toml
  [[hooks.PreToolUse]]
  matcher = "bash"             # a regex over tool names
  command = "~/bin/no-force-push.sh"
  ```

  Events: `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `Stop`,
  `SubagentStop`, `SessionEnd` (when the session exits, only if a turn ran). A `PostToolUse` hook that prints something (or exits 2) shows its output to
  the model, which makes a cheap stand-in for an editor's diagnostics: run the type checker
  after every edit.

  ```toml
  [[hooks.PostToolUse]]
  matcher = "edit|write"
  command = "cargo check --quiet 2>&1 | head -30; exit 0"
  ```

  Hooks can also sit in `~/.killi/settings.json` in Claude Code's own shape
  (`{"hooks": {"Stop": [{"matcher": "", "hooks": [{"type": "command", "command": "…"}]}]}}`), which
  run after the TOML ones: a tool that installs Claude Code hooks can install them for killi
  the same way. Each hook gets the session's id as `session_id`, and `killi --resume <id>`
  continues that session in its folder.

  `KILLI_NO_HOOKS=1` runs a session with every hook off.

- **Entire:** killi sessions checkpoint to [Entire](https://entire.io), which mirrors the
  repo and links each commit to the session behind it (see the
  [quickstart](https://docs.entire.com/quickstart)). `entire agent add` has no killi entry,
  but killi speaks Claude Code's hook protocol, so the wiring in `/update-config` (seven
  hooks in `~/.killi/config.toml`) checkpoints every session on start, prompt, tool use,
  stop and exit.

- **Web:** `web_search` finds pages and `fetch_url` reads them. Without setup, search reads
  Brave's public results page, which can turn automated requests away. `/web-search-config`
  asks for the service and what it needs, writes `[search]` and applies it at once; by hand
  (`provider` is `"brave"`, `"tavily"`, `"keenable"` or `"searxng"`):

  ```toml
  [search]
  provider = "brave"
  api_key_env = "BRAVE_API_KEY"   # or: api_key = "..."
  ```

  `"searxng"` points at your own instance instead of a key — self-hosted, with the json format
  enabled (`settings.yml`: `search → formats: [html, json]`) — and takes an optional key:

  ```toml
  [search]
  provider = "searxng"
  url = "http://localhost:8888"
  ```

  `"keenable"` works with no key (its public endpoint, rate limited per IP) or with one:

  ```toml
  [search]
  provider = "keenable"
  api_key_env = "KEENABLE_API_KEY"   # optional
  ```

- **Images:** `/image <prompt>` generates a picture into the working folder through any
  service that speaks the OpenAI images API. With no `[image]` table it asks step by step —
  a preset (OpenAI, xAI, SiliconFlow) or any endpoint, then the model, the key and a size —
  writes the table and draws the picture asked for; `/image config` sets it up again.
  By hand:

  ```toml
  [image]
  base_url = "https://api.openai.com/v1"   # /images/generations is called on it
  model = "gpt-image-1"
  api_key_env = "OPENAI_API_KEY"   # or: api_key = "..."
  size = "1024x1024"   # optional
  ```

  `fetch_url` also renders pages that need JavaScript, takes screenshots of them (`screenshot`,
  for checking a local dev server's UI) and fetches raw bodies (`raw`), all through Moli when
  it is installed (`KILLI_MOLI`, `~/.local/bin/moli`, or `moli` on `PATH`), else the Chrome,
  Chromium, Edge or Brave in `/Applications` on macOS or on `PATH` on Linux (or `KILLI_CHROME`)
  run headless with a throwaway
  profile. A page whose static HTML has no readable text is rendered automatically.

## How it works

Providers cache the start of a prompt, so a request that begins exactly like the last one is
cheaper and faster ([OpenAI](https://platform.openai.com/docs/guides/prompt-caching),
[Anthropic](https://docs.anthropic.com/en/docs/build-with-claude/prompt-caching)). killi keeps
that start identical:

- The system prompt, your `AGENTS.md` files and the tool definitions are built once when the
  session starts and never change. Plan mode blocks writes when a tool runs instead of removing
  tools; MCP servers are reached through one fixed tool; subagents get the same prompt and tools.
- Messages are stored exactly as sent, tool-call arguments and reasoning included, and nothing
  earlier is ever edited or merged. Notes from killi to the model go at the end. Only
  compaction rewrites history, and it keeps your requests and the newest steps word for word.
> On MiMo, changing the tool list mid-session dropped a request's cached tokens to zero,
> history included. That measurement shaped the rest.

The design, with the measurements behind each choice, is in
[docs/decisions.md](docs/decisions.md).

## Known limitations

- **macOS (arm64, Intel) and Linux (x64/arm64) only.** killi ships for macOS and Linux; Windows is not supported yet.
- **Early software.** Used daily by its author, but expect rough edges; `/undo` and git are your safety nets.
- **Small benchmark set.** The capability tests cover 14 tasks, and measurements were taken on a small number of machines and models — see [Size and memory](#size-and-memory) and [Capability tests](#capability-tests).

## Development

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
python3 scripts/eval.py verify   # every capability task fails as given and passes when solved
```

Releases are described in [RELEASING.md](RELEASING.md).

## License

[MIT](LICENSE)
