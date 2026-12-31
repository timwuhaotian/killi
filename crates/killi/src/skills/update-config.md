---
name: update-config
description: Read, explain or change killi's own configuration: ~/.killi/config.toml (default_model, providers, models, thinking, agent, skills, hooks, mcp, prompt, ui, search), the MCP server files, the project's .killi/config.toml and the other files under ~/.killi. Use when asked where killi's config is, what a setting does, or to add or change a model, provider, API key, hook, MCP server or the system prompt.
---

# killi's configuration

Built into this killi, so it describes the version running. First read the files below that
exist and say which you found; then explain or edit. Never show an API key: shorten it to its
first few characters. `~` is `$HOME`; nothing else moves these paths.

## Files

| Path | Holds |
|---|---|
| `~/.killi/config.toml` | the config, TOML; everything under "Keys". `killi init` writes a starting one (mode 0600), `killi import [tool]` copies another agent's (kimi, pi, omp, opencode, codex, claude, gemini; `import-kimi` still works) |
| `~/.killi/mcp.json` | user MCP servers, `{"mcpServers": {...}}` as Claude Code and Kimi Code write it |
| `<project>/.mcp.json` | project MCP servers, same format; the project is the nearest folder with `.git` |
| `<project>/.killi/config.toml` | project config; only `[mcp] eager = ["name"]` is read: servers to start with the session, with native tools, after a one-time trust check per repo (kept in `~/.killi/trusted.json`) |
| `~/.killi/mcp-off.json` | servers turned off with `/mcp`, kept for later sessions |
| `~/.killi/command-guide.json` | that the first-run guide already asked which command name to install killi under |
| `~/.killi/last-model.json` | the last `/model` pick; new sessions start on it unless `-m` names a model (the effort is per model: `default_effort` in its `[models]` entry, which `/effort` writes) |
| `~/.killi/memory.md` | the user's memory: a format comment, then one `- fact` per line, sent after the instructions in every session's prompt; `/memory` lists it, `/remember <fact>` adds, `/memory forget N` removes, and the `memory` tool lets the agent add, replace or remove one by its text, and save a `(learned)` one from your corrections on its own (20 entries, 4 KB, at most 8 learned, the oldest learned dropped first; subagents and plan mode read it only) |
| `~/.killi/sessions/<folder>/` | session logs (`-c`, `-r`, `/resume`, `/prune`) and `later.md`; `<folder>` is the working directory with `/` as `-` |
| `~/.killi/snapshots/` | the bare git repositories `/undo` restores from |
| `~/.agents/skills/`, `<project>/.agents/skills/`, `<project>/.claude/skills/` | skills: folders with a `SKILL.md`; the first with a name wins, and `update-config` is built in |
| `~/.agents/AGENTS.md`, then `AGENTS.md` (or `CLAUDE.md`) from the project root down to the working directory | instructions in the system prompt |

## Keys in `~/.killi/config.toml`

A model is named `<provider>/<model>`, picked with `-m`, `/model` or `default_model`.

- `default_model = "alias"` names an entry under `[models]`. Without it, `-m` is required.
- `backup_model = "alias"`: the model every session switches to when its own exhausts its
  retries on a 429 rate limit. `/backup-model` sets and applies it at once, in this session
  and every new one (`/backup-model none` drops it); a hand edit takes the next killi start.
- `worker_model = "alias"` selects a tool-capable model for fresh subagents and swarms. This sends
  their instructions, task and tool results to that model's provider. Forks keep the parent's
  model, effort and history. Omit to inherit the parent model.
- `worker_effort = "low"` overrides thinking for fresh workers only. Use a value supported by
  the worker model. With `worker_model` alone, workers use that model's default effort; with
  neither key they inherit the parent's effort. `/reload` applies both to new workers.
- `advisor_model = "alias"`: the stronger model a session's model asks through its `advisor`
  tool when it wants a second opinion. A session has the tool only when it starts with an
  advisor set, so `/advisor` applies it at once where the tool is already there and from `/new`
  otherwise (`/advisor off` drops it); a hand edit takes the next killi start.
- `advisor_orchestrate = false` keeps the `advisor` tool but stops the advisor from planning each
  turn and reviewing its end. It is on by default: a session with an advisor asks it for the next
  task before its first request and for a review before it ends, and a session whose advisor is
  unset or fails goes on without it. `/reload` applies a hand edit.
- `[providers.<name>]`: `type` ("openai" for Chat Completions and compatible APIs,
  "anthropic" for Messages, "openai_responses" for Responses, "chatgpt" for the user's
  ChatGPT plan: no key, `killi login chatgpt` signs in and adds the plan's models; "grok" the
  same for a Grok subscription with `killi login grok`, always on `https://api.x.ai/v1`;
  "copilot" the same for a GitHub Copilot subscription with `killi login copilot`, on
  `https://api.githubcopilot.com` unless the provider sets another endpoint), `base_url`
  (default `https://api.openai.com/v1`, or `https://api.anthropic.com` for anthropic), one of
  `api_key` or `api_key_env` (the name of an environment variable, which wins when both are
  set), `custom_headers = { "X-Name" = "value" }`, `tool_names = { bash = "run_command" }`
  (every protocol sends the mapped names and reads replies back under killi's, for an API
  that refuses another client's tool names), `session_header` (a header that carries
  the conversation's ID on every request, such as OpenCode Go's `x-opencode-session`), and
  `ca_file` (a PEM certificate trusted on top of the public roots, for an endpoint on a
  private CA such as a self-hosted server on a LAN or VPN; `~/` expands).
  `killi login` signs in to one of six services: `chatgpt`, `command-code`, `grok` and
  `copilot` in the browser (command-code falls back to a pasted key), `opencode-go` with the
  key from its console (pasted, or `$OPENCODE_API_KEY` when confirmed) and `muse-code` with the
  muse CLI's key (`LLM|…`); each writes the provider and its models. In the TUI `/provider`
  does the same for 11 presets — `muse-code`, `opencode-go`, `command-code` and the API-key
  eight (`anthropic`, `kimi`, `mimo`, `minimax`, `qwen`, `stepfun`, `unisound`, `zai`) —
  always from a pasted key, so command-code's `/provider` never opens the browser and
  `$OPENCODE_API_KEY` only works in `login`. Bare `/provider` opens the preset picker. Run
  again on a provider the config already has, they set the fields the preset owns (the key,
  `type`, `base_url`) and keep the rest, so either one repairs a broken provider; only
  muse-code's preset owns `tool_names` (the mapping Meta needs), so only it repairs a `meta`
  provider that has none.
- `[models_filter.<provider>]`: `include` and `exclude` patterns, each a full alias or a
  model id, with a trailing `*` matching a prefix; only included models are listed, synced
  and started, `exclude` wins, and a provider without the table keeps every model.
- `[models."<provider>/<model>"]`: `provider` (a `[providers]` name), `model` (the API's
  model id), `protocol` (overrides the provider's `type` for this model), `base_url` (overrides
  the provider's, for a gateway with a URL per API), `cache_control = true`
  (Chat Completions only: mark the system message and the newest message for a gateway that
  passes it to Claude on Bedrock; without it that model re-bills the whole prompt each turn),
  `display_name` (the short name the UI shows; without it the alias),
  `max_context_size`
  and `max_output_size` (tokens), `capabilities` (`"image_in"` lets the model take images; `"thinking"` and `"tool_use"` enable those capabilities, or use a table such as `{ image_in = true, thinking = true, tool_use = true }`; `always_thinking`, `fast` and `persistent` describe explicit support), `default_effort` (the model's own thinking level; `/effort`
  saves the last pick here) and `support_efforts = [...]` (what `/effort` offers; without them:
  off, on, low, medium, high). `catalog_capabilities` is the provider catalog's managed layer under the user's `capabilities`; login sync refreshes it without replacing user overrides. Legacy capability arrays enable only what they name; use a table to disable a field explicitly. Root, subagent and pair models need `tool_use`; advisors can be text-only. Fast and persistent need known support only when explicitly requested.
- `[thinking]`: `enabled = false` turns reasoning off, except for `always_thinking` models,
  which ignore it and keep reasoning; otherwise each model reasons
  at its `default_effort`, else the middle of its `support_efforts`, else the provider's default.
- `[agent]`: `compact_at` (an input-token count, e.g. `300000`, or a share of the model's context window already used, as a string, e.g. `"80%"` (the actual trigger also deducts the output reserve); unset: 70% of `max_context_size`, or 256000 when the window is unknown; a percentage is capped at 85% of the window and falls back to 256000 when the window is unknown; `0` / `"0%"` disables proactive compaction), `plan_allow = ["make -n"]` (extra command prefixes bash may run in plan mode),
  `notify_after` (seconds a turn takes before a desktop notification, default 10),
  `notify` (false turns every notification, bell and terminal status report off),
  `swarm_parallel` (subagents one `agent_swarm` call runs at once, default 8; `/swarm parallel <n>` writes it),
  `subagent_timeout` (minutes a subagent may run before it is stopped and reported as timed out, default 30, 0 for no limit),
  `swarm = false` (start sessions with swarm mode off; it is on by default, and `/swarm on|off` writes it),
  `verbosity = "ultra-concise"` (replies in the fewest words that keep the meaning; `"normal"` by default, and `/verbosity` writes it; an older `mode = "ultra-concise"` line still reads as the verbosity),
  `mode = "orchestrate"` (every `agent` and `agent_swarm` call runs in the background while the user keeps talking to the main agent; `"focus"` by default, where they run in the foreground and move to the background when the user sends a message; `/mode` writes it, and picking `focus` removes the line),
  `peers = false` (keep this machine's other killi sessions from seeing this one, asking it about its work and messaging it, and don't tell the model about the sessions in its repository; on by default),
  `max_steps` (requests one turn no one watches makes before it is asked to wrap up: `-p`, subagents, swarm members and tasks other sessions send; default 200, `0` turns it off),
  `max_steps_interactive` (the same for a turn the user watches in the terminal; no limit by default, and `0` is none),
  `max_turn_seconds`, `max_turn_tokens`, `max_turn_requests` and `max_turn_subagents` (shared limits for the root turn and its subagents; unset or `0` leaves that dimension unlimited).
- `[skills] dirs = ["~/other/skills"]`: skill folders used instead of `~/.agents/skills`; the
  project's own folders are always read.
- `[[hooks.<Event>]]` with `matcher` (a regex over tool names; none matches every tool),
  `command` (sh, with the event as JSON on stdin) and `timeout` (seconds, default 60). Events:
  `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `Stop`, `SubagentStop`,
  `SessionEnd` (runs when the session exits, only if a turn ran). Exit code 2 blocks and
  sends stderr to the model; a `PostToolUse` hook's output goes to the model too.
- `[mcp] eager = ["name"]`: servers that start with every session and get native tool
  definitions; other servers start when first used through the `mcp` tool.
- `[prompt] system = '''...'''`: the system prompt's guidance in place of the built-in text;
  `killi init` adds the built-in text to a config without it. Blank means built in.
- `[ui]`: `theme` (the color theme `/theme` picks: "default" or a named skin `/theme`
  lists, such as "batman" or "snow-and-ice" — the named ones are made for a dark terminal — or "dark"/"light"
  to pin the default; without it the default asks the terminal, then reads `COLORFGBG`),
  `fullscreen = true` (take the whole screen, with the prompt on the bottom rows;
  without it only Kil does that), `recap = false` (no automatic 100-character recap after a
  turn that used tools; `/recap` still asks for one), `skydive_input` (macOS 14+: "text" by
  default, or "audio" for dictation). `/skydive default text` or `/skydive default audio`
  saves the choice for the next panel without opening it.
- `[search]`: `provider` ("brave", the default, "tavily", "keenable" or "searxng"), `url` (the SearXNG
  instance) and `api_key` or `api_key_env` for `web_search`. `web_search` tries the
  configured provider first (a transient failure — 429, 5xx, network — is retried once),
  then falls back to any other source the table makes usable and to Brave's public page
  last, which needs no key and can refuse; one `api_key` serves one provider, so a keyed
  fallback to another API is not picked up from this table. "keenable" works without a key
  (its public endpoint, rate limited per IP); a key moves it to the keyed endpoint. "searxng" asks
  `{url}/search?q=…&format=json`, so the instance must enable the json format.
  `/web-search-config` asks for all of this and writes the table itself; picking SearXNG
  without an instance offers to start one with Docker (container `killi-searxng`, localhost
  only, settings killi writes under `~/.killi/searxng`), reusing anything already answering
  on the port.
- `[image]`: `base_url` (such as "https://api.openai.com/v1"; `/image` calls
  `{base_url}/images/generations`), `model`, `api_key` or `api_key_env`, and an optional
  `size` ("1024x1024"). `/image` with none of it asks step by step and writes the table
  itself; `/image config` redoes the setup. `/image`'s own setup applies at once; a hand
  edit takes `/reload` or the next killi start.

An MCP server in `mcp.json` has `command`, `args`, `env` (stdio) or `url`, `headers`,
`bearerTokenEnvVar` (HTTP), plus `enabled` (false leaves it out) and `toolTimeoutMs`.

## Entire checkpoints

`entire agent add` has no killi entry, but killi speaks Claude Code's hook protocol, so the
`claude-code` handlers work unchanged. Paste this into `~/.killi/config.toml` — a project's
`.killi/config.toml` only reads `[mcp]`, so hooks must live in the user config. Without the
`entire` CLI on PATH each hook exits 0 at once, so the same config is safe everywhere:

```toml
[[hooks.SessionStart]]
command = "command -v entire >/dev/null 2>&1 || exit 0; exec entire hooks claude-code session-start"
timeout = 30

[[hooks.UserPromptSubmit]]
command = "command -v entire >/dev/null 2>&1 || exit 0; exec entire hooks claude-code user-prompt-submit"
timeout = 30

[[hooks.PreToolUse]]
matcher = "agent|agent_swarm"
command = "command -v entire >/dev/null 2>&1 || exit 0; exec entire hooks claude-code pre-task"
timeout = 30

[[hooks.PostToolUse]]
command = "command -v entire >/dev/null 2>&1 || exit 0; exec entire hooks claude-code post-task"
timeout = 120

[[hooks.Stop]]
command = "command -v entire >/dev/null 2>&1 || exit 0; exec entire hooks claude-code stop"
timeout = 120

[[hooks.SubagentStop]]
command = "command -v entire >/dev/null 2>&1 || exit 0; exec entire hooks claude-code subagent-stop"
timeout = 120

[[hooks.SessionEnd]]
command = "command -v entire >/dev/null 2>&1 || exit 0; exec entire hooks claude-code session-end"
```

Like other `[hooks]` changes, it takes the next killi start.

## Making a change

Edit the file with the edit tool, keep other keys as they are, and say how the change takes
effect:

- `[prompt]`, `[skills]`, `AGENTS.md` files, skill folders: `/reload` in the running session.
- `~/.killi/memory.md`: `/memory`, `/remember` and the `memory` tool apply it at once, in this
  session and every new one; a hand edit takes `/reload` or a session started afterwards.
- `[providers]`, `[models]`, `[thinking]`, `backup_model`: `/reload`, then `/model` or `/effort` picks them
  up; sessions started afterwards too. `advisor_orchestrate`: `/reload`.
- `[search]`: `/web-search-config` sets and applies it at once, in this session and new ones;
  a hand edit takes the next killi start (`/exit`, then `killi -c` continues this session).
- `[agent]`, `[hooks]`, `[mcp]`, `[ui]` and the MCP files: the next killi start
  (`/exit`, then `killi -c` continues this session).
