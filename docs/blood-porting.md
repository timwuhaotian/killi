# Blood porting rules and contracts

## Environment

```sh
export PATH="/tmp/blood-toolchain/bin:$PATH" BLOOD_TOOLCHAIN=local BLOOD_TOOLCHAIN_AUTO=0 BLOOD_DAEMON=0
MAIN=/Users/wuhaotian/code/killi/.worktrees/feature/blood-rewrite
```

Toolchain: Blood `v0.0.23` (pre-alpha). Full language skill: `/tmp/blood-toolchain/toolchains/v0.0.23/share/skill/SKILL.md`, references under `references/`. Always check unfamiliar APIs with `blood map --sig 'prefix.*'` or `blood show Type` from a scratch dir (never guess method names).

Dependencies already in root `package.blood` and pre-locked in `package.lock`: `http`, `toml`, `regex`, `tui`, `walk`, `pty`, `md`, `fuzzy`. `std` has `std.json` (`Value`, `Writer`, `Cursor`, `Framer`, `Doc`, `Value.parse`, `encode`), `std.crypto` (`sha256`), `std.enc` (`base64_encode_into`, `base64_decode_vec`), `std.sys.Fs` (`write_atomic`, `read_text`, `exists`, `make_dir_all`, `list`, `with_lock`), `std.sys.Process` (`command`, `shell_command`, `spawn_io`, `run`), `std.tasks` (`scope`, `fork`, `Channel`, `Shared`, `Mutex`, `CancelToken`), `std.os.target()` / `@target(os: ...)`.

## Code style

- No comments in `.blood` code (`//` or `///`), except external-system notes or `// SAFETY:`. Self-explanatory names.
- Keep files under ~600 lines. Split into multiple `.blood` files inside your owned directory.
- Every `.blood` file starts with its namespace line, e.g. `namespace killi.tools`.
- No imports: reference public items by qualified path (`killi.core.ToolCall`, `killi.llm.send`) or within your own namespace by bare name.
- Mark cross-file/cross-namespace types, fields and functions `pub`. Never rely on `priv` fields across files (write access to fields is namespace-scoped).
- Use `killi.core.Error` as the shared failure enum for cross-module fallible functions. Tools return `killi.core.ToolOutput` (`ToolOutput.ok(...)`, `ToolOutput.fail(...)`) with `is_error` instead of failing.

## Blood syntax rules that bite

- Order: `fn f(x: T) -> U needs { S } fails { E }` (`needs` before `fails`). Both `needs` and `fails` are explicit on non-test functions. `test "name" { ... }` needs no `needs`/`fails` row and may use `?` directly.
- `let` is mutable binding. There is no `var` and no `let mut`. Loop bindings: `loop (i: u64 = 0) { ... continue(i + 1) }` (or `break`); `for x in xs` borrows elements.
- `for x in xs` borrows `x`: write `x.clone()` to push/return/store it. `match` on a borrowed value borrows string payloads: `v.clone()`, `raw.clone()`.
- Slices `s[a..b]` borrow: `.clone()` (or `.trim_end().clone()`) to store into an owned `str`. Byte boundary safety: `s.floor_char_boundary(n)`.
- Params are read borrows unless `mut` or `move`. `mut` parameter syntax is `mut ctx: ToolContext` (not `ctx: mut T`), passed `mut ctx` or `mut local`. Consuming param: `move text: str` (or `.clone()` inside).
- Struct literal: `Full.Name { field: x }` or `Name {}` only if `Name` resolves (not `.Config {}` — `.Variant {}` shorthand is only for enum variants with an expected type). Tuple params/returns: `(A, B) -> R` and `(a, b)`. There is no `-> Bool`; write `bool`.
- Avoid bare `.None` directly inside `catch` arms: write `return .None` or `Option.None`. `?? fallback` works on `Result`/`Option`.
- Catch pattern names an error: `expr catch { std.sys.IoError { .. } => ..., std.Malformed { .. } => ... }`; `toml.Error` is a struct error (`toml.parse(text)?` in a `test` or `?? fallback`).
- Linear values must be consumed/released: `std.sync.Shared` (`Shared.release`, `Shared.release_mutex`, `release_atomic`), `HttpStream` (`defer http.HttpStream.close(move s)`), `std.os.Fd` (`close`). Avoid storing linear handles in shared structs; prefer plain `Vec`/`Map`/`str` structs and `std.sys.Fs.write_atomic(path, std.bytes.of_str(text))`.
- Closures stored in types (`fn(...) -> R`) cannot capture. Pass non-capturing function pointers or `Channel`/`Sink` handles for cross-task events.
- Platform guards: `if std.os.target() is .MacOs { ... }` or `@target(os: ...)` so Linux builds prune macOS-only code.
- Strings: `s.push(t)`, `"${x}"` interpolation, `std.text.join(vec, sep)`, `s.lines()`, `s.split(sep)`, `std.text.show(x)` for ints. Base64: `std.enc.base64_encode_into` (check `blood map 'std.enc*' --sig` for helpers).
- JSON: `std.json.Value` variants are `.Null`, `.Bool { value }`, `.Number { value }`, `.Str { value }`, `.List { items }`, `.Object { keys, values }`. Easiest build path: `let w = std.json.Writer.new(); w.begin_object(); w.field_str(...); w.end_object(); std.json.Value.parse(w.finish())`. Read via `killi.core.jget/jstr/ju64/jbool` or `v.get(k)` (`fails { std.NotFound }`), `v.as_str()`, `v.as_u64()`, `v.as_bool()`, `v.len()`, `v.at(i)`. `std.json.encode(v)` encodes compactly.

## Shared core (`namespace killi.core`, already implemented; DO NOT EDIT)

Types in `src/core/types.blood`, `src/core/seams.blood`, `src/core/route.blood`:
- `Mode` (`.Focus`, `.Orchestrate`), `Verbosity` (`.Normal`, `.UltraConcise`), `Support`, `Protocol` (`.OpenAi`, `.Anthropic`, `.Responses`, `.CommandCode`), `PlanKind`, `Thinking` (`.Off`, `.On`, `.Effort { effort }`).
- `Capabilities`, `CapabilityPatch`, `ProviderConfig`, `ModelConfig`, `ResolvedModel` (`ResolvedModel.redacted_key`), `CompactAt`, `BudgetLimits`, `AgentSettings`, `Config` (all fields `pub` with defaults — build with `killi.core.Config { ... }`).
- `Usage`, `ToolCall { id, name, arguments: str, extra_content }`, `ToolSpec { name, description, parameters: std.json.Value }`, `ToolOutput` (`ToolOutput.ok`, `ToolOutput.fail`), `Image`, `Todo`, `Question`, `Slot`, `AgentEvent` (all Rust event variants; `Sub` wraps `Box<AgentEvent>`), `Error` (`Error.invalid`, `Error.io`, `Error.json`, `Error.http`, `Error.message`, `from_bad`), `home_dir()`, `killi_home()`.
- `LlmReply { text, reasoning, reasoning_key, reasoning_items, tool_calls, finish_reason, usage, unread_fields }`, `Delta` (`.Text`, `.Reasoning`, `.Tool`, `.Retry`), `FailureKind`, `ProviderFailure`, `SearchSettings`, `ToolContext` (`cwd`, `spill_dir`, `images`, `read_only`, `search`, `session_id`, `session_dir`), `McpServerConfig`, `McpToolInfo`, `SessionLog`, `SessionInfo`, `SkillInfo`.
- JSON/message helpers: `jget`, `jstr`, `jstr_opt`, `ju64`, `jbool`, `jrole`, `msg_system`, `msg_user`, `msg_tool`, `msg_assistant(text, reasoning, calls)` (writes OpenAI `tool_calls` with string `arguments`), `msg_content_text`, `toml_to_json(toml.Value)`, `string_list`.
- FS/mode helpers: `write_atomic_text(path, text)` (`needs { std.sys.Fs } fails { Error }`), `read_text_opt(path) -> Option<str>` (`needs { std.sys.Fs }`), `last_orchestrate_state(messages) -> bool`, `last_concise_state(messages) -> bool`.
- Constants: `SYSTEM_PROMPT`, `ORCHESTRATE_ON`, `ORCHESTRATE_OFF`, `CONCISE_ON`, `CONCISE_OFF`, `TOOL_*` names, `route_tool(name, native) -> Route`, `mcp_native_name(server, tool)`.

## Frozen cross-module seam signatures (keep these exact)

- `namespace killi.config` (`src/config/core/api.blood`):
  - `load() -> Config needs { std.sys.Fs, std.sys.Env } fails { Error }`
  - `load_from(path: str) -> Config needs { std.sys.Fs } fails { Error }`
  - `parse_toml_config(text: str) -> Config fails { Error }`
  - `resolve_model(cfg: Config, alias: str) -> ResolvedModel needs { std.sys.Env } fails { Error }`
  - `resolve_default(cfg: Config) -> ResolvedModel needs { std.sys.Env } fails { Error }`
  - `last_choice() -> Option<str> needs { std.sys.Fs, std.sys.Env }`
  - `save_choice(alias: str) needs { std.sys.Fs, std.sys.Env }`
- `namespace killi.llm` (`src/llm/runtime/api.blood`):
  - `send(model: ResolvedModel, messages: Vec<std.json.Value>, tools: Vec<ToolSpec>, on_delta: (Delta) -> ()) -> LlmReply needs { http.Client, std.sys.Clock } fails { Error }`
  - `estimate_tokens(text: str) -> u64`
  - `context_tokens(messages: Vec<std.json.Value>) -> u64`
  Pure wire contract owned by `llm-wire` (same namespace `killi.llm`, do not duplicate names):
  - `encode_request(model: ResolvedModel, messages: Vec<std.json.Value>, tools: Vec<ToolSpec>, stream: bool) -> str fails { Error }`
  - `endpoint_url(model: ResolvedModel) -> str`
  - `header_pairs(model: ResolvedModel, stream: bool) -> Vec<(str, str)>`
  - `parse_complete_body(protocol: Protocol, body: str) -> LlmReply fails { Error }`
  - `apply_sse_data(protocol: Protocol, data: str, mut reply: LlmReply, on_delta: (Delta) -> ()) -> bool fails { Error }` (returns `true` when stream finished)
- `namespace killi.tools` (`src/tools/local/api.blood`):
  - `specs(names: Vec<str>, plan_mode: bool) -> Vec<ToolSpec>` (empty `names` means all)
  - `execute(call: ToolCall, mut ctx: ToolContext) -> ToolOutput needs { std.sys.Fs, std.sys.Process, std.sys.Env, http.Client }` (item implements local dispatch; main agent extends bash/web/mcp/agent routing at integration)
  - Other tool owners export (same namespace `killi.tools`):
    - `bash`: `exec_bash_tool(name: str, args: std.json.Value, mut ctx: ToolContext) -> Option<ToolOutput> needs { std.sys.Fs, std.sys.Process, std.sys.Env }`
    - `web`: `exec_web_tool(name: str, args: std.json.Value, mut ctx: ToolContext) -> Option<ToolOutput> needs { std.sys.Fs, std.sys.Process, std.sys.Env, http.Client }`
- `namespace killi.session` (`src/session/api.blood`):
  - `create(cwd: str) -> SessionLog needs { std.sys.Fs, std.sys.Env } fails { Error }`
  - `record(log: SessionLog, entry: std.json.Value) needs { std.sys.Fs } fails { Error }`
  - `load_messages(path: str) -> Vec<std.json.Value> needs { std.sys.Fs }`
  - `list(cwd: str) -> Vec<SessionInfo> needs { std.sys.Fs }`
- `namespace killi.skills` (`src/skills/api.blood`):
  - `load(cwd: str, extra_dirs: Vec<str>) -> Vec<SkillInfo> needs { std.sys.Fs, std.sys.Env }`
  - `render_prompt_list(skills: Vec<SkillInfo>) -> str`
  - `match_command(skills: Vec<SkillInfo>, name: str) -> Option<SkillInfo>`

## Isolated testing protocol (MANDATORY)

Never run `blood` in `$MAIN` and never edit outside your owned directories. Another agent's half-written file can break package load if you test in `$MAIN`.

```sh
export PATH="/tmp/blood-toolchain/bin:$PATH" BLOOD_TOOLCHAIN=local BLOOD_TOOLCHAIN_AUTO=0 BLOOD_DAEMON=0
MAIN=/Users/wuhaotian/code/killi/.worktrees/feature/blood-rewrite
WORK=$(mktemp -d /tmp/killi-agent-test.XXXXXX)
mkdir -p "$WORK/src" "$WORK/prompt"
cp "$MAIN/package.blood" "$MAIN/package.lock" "$WORK/"
cp "$MAIN/prompt/system.md" "$WORK/prompt/"
cp "$MAIN/src/main.blood" "$WORK/src/main.blood"
rsync -a --delete "$MAIN/src/core/" "$WORK/src/core/"
# Copy ONLY your owned directories, plus the api.blood seam files you reference:
cp "$MAIN/src/llm/runtime/api.blood" ... # into "$WORK/src/llm/runtime/api.blood" (mkdir -p first)
# Then run from $WORK with its own --db:
cd "$WORK"
set -o pipefail
blood test killi.your_namespace --db "$WORK/.db" --all-reaching
```

Rules:
- `rsync -a --delete` from `$MAIN/src/<your-owned-dir>/` to `"$WORK/src/<dir>/"` on each run so edits in `$MAIN` are what you test. Authoritative output is ONLY the files you write in `$MAIN`.
- Copy `api.blood` seam files for cross-module seams you call. If calling a pure function from another owned module that is already implemented, copy only its directory/files; if its tests then pull unfinished transitive code, test your pure units directly and report integration points for the main agent.
- `blood test <namespace>` matches tests in that namespace; exits `2` if zero tests matched. Add tests before concluding pass. Use `--all-reaching` so unreferenced changes still get checked via tests that reach them; run `blood check src/<your_dir> --db "$WORK/.db"`? `blood check` takes a path inside package — test that in `$WORK` (`blood check` with `--db`).
- Hard finish gates per agent in `$WORK`: `blood check src/<your_dir> --db "$WORK/.db"` (`ok: check` — checks ALL definitions, not just test-reached ones) AND `blood test killi.<your_ns> --db "$WORK/.db"` green. Also run `blood lint src/<your_dir> --db "$WORK/.db"` and fix real issues you introduce (shadowing, unwired private helpers, Copy); `unwired_export` warnings on public APIs that main will wire later are expected pre-integration. Copy seam stubs you depend on into `$WORK` before `blood check src/<your_dir>` if they reference other modules.
- At the end: `rm -rf "$WORK"` after confirming your files are in `$MAIN`.

## Product invariants (from AGENTS.md and Rust code)

- Fixed tool list order for a session: never add/remove/reorder tools mid-session. Plan mode blocks behavior when a tool runs (`killi.plan` / tool execution gate), not by mutating advertised tools unless the Rust code specifically swaps sets on explicit mode transitions — port what Rust does.
- History is OpenAI-format `std.json.Value` messages, append-only, stored exactly as sent. `<system-reminder>` notes go at the end as `role: "user"` messages. A `skydive` frame is a request-only attachment, never written to history or session log. Only compaction, `/reload` and `Agent` prompt take-back rewrite history; take-back removes only the prompt before the first token and preserves prefix cache.
- Provider adapters convert OpenAI-format history deterministically every time. Credentials are never printed in errors, logs or `Show` output.
- Read the relevant Rust code and its Rust tests before porting. Port real behavior and constants (not placeholder returns), and port a substantial set of unit tests to `*_tests.blood` inside your owned directory. Do not edit `crates/` (it is reference source only; main agent deletes it after integration).
