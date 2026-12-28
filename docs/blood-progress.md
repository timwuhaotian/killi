# Blood rewrite progress (paused)

Status: **paused** — waiting for Blood (`anomalyco/blood`) to mature beyond early pre-alpha (`v0.0.23`, used here). User decision on 2026-12-26: record progress, save branch and Draft PR, resume later.

Branch: `feature/blood-rewrite`
Target end state (approved design): Approach A — single Blood package `killi` at repo root (`package.blood`, `toolchain: "0.0.23"`, entry `killi.main`), maximal feature parity with the Rust agent, Rust `crates/`/`Cargo.*` removed only at final integration. Full plan in `docs/plans/2026-12-26-blood-rewrite.md`, contracts and syntax pitfalls in `docs/blood-porting.md`.

## Environment used

- Blood `v0.0.23` installed via official installer into `/tmp/blood-toolchain` (not `~/.blood`). Reinstall after reboot/cleanup if `/tmp` was purged:
  `curl -fsSLO https://github.com/anomalyco/blood/raw/HEAD/tools/install/install.sh && sh install.sh --root ~/.blood`
  Pin `0.0.23` in manifest matched the tested toolchain.
- Required env when using `/tmp/blood-toolchain`:
  `export PATH="/tmp/blood-toolchain/bin:$PATH" BLOOD_TOOLCHAIN=local BLOOD_TOOLCHAIN_AUTO=0 BLOOD_DAEMON=0`
- Clang: Apple clang 21.0.0 on macOS arm64 (macOS 27.0).
- Dependencies already locked in `package.lock` and cached in `~/.cache/blood/v1/pkgs`: `http` (+`tls` 1.3, SSE), `toml`, `regex`, `tui`, `walk`, `pty`, `md`, `fuzzy`.

## Completed and verified

- Task 1 foundation (main agent): `package.blood`, `package.lock`, `.gitignore` (`/.blood` etc. + `/killi`), `prompt/system.md` copy, `killi.core` shared types/JSON/message/FS/mode/route helpers (`src/core/*.blood`), embedded `SYSTEM_PROMPT` and mode/verbosity reminder constants (`src/core/text_consts.blood`), frozen seam stubs for config/llm/tools/session/skills, `src/main.blood` minimal placeholder returning `0` (real CLI entry not wired yet), `src/integration/seams_tests.blood`.
- `config-core` (`src/config/core/`, namespace `killi.config`): TOML config parse/load, model resolution, API key env resolution, capabilities/surfaces, model catalog add/filter, all 11 provider presets + custom/zai served model fetch, config template/guide/init, comment-preserving TOML edits. Frozen `api.blood` signatures preserved. 49 module tests.
- `config-edit-import` (`src/config/edit/`, namespace `killi.config`): pure TOML text edits and FS wrappers, YAML subset parser, importers for Claude/Gemini/Codex/Kimi/Pi/OMP/OpenCode. 28 tests.
- `llm-wire` (`src/llm/wire/`, namespace `killi.llm`): pure `encode_request`, `endpoint_url`, `header_pairs`, `parse_complete_body`, `apply_sse_data` for OpenAI (chat + Gemini variants), Anthropic, OpenAI Responses and CommandCode, cache_control/reasoning/thinking signatures/image omission/tool-name maps. 52 tests.
- `llm-runtime` (`src/llm/runtime/`, namespace `killi.llm`): `send`/`send_stream`/`send_streaming` over `http.Client` with SSE/NDJSON parsing, bounded retry + backoff + `std.time.sleep` via `std.sys.Clock`, error classification, secret redaction, `SseLines` framer, `Pacer`, token estimates. 52 tests. `send` frozen signature unchanged (`needs { http.Client, std.sys.Clock } fails { killi.core.Error }`).

Verified subset check (fresh scratch dir, clean `--db`, containing only `src/core` + `src/config/core` + `src/config/edit` + `src/llm/wire` + `src/llm/runtime` + minimal `src/main.blood` + `package.blood`/`package.lock`):
- `blood check src --db "$WORK/.db"` → exit 0, `ok: check`
- `blood test --db "$WORK/.db"` → exit 0, `listed=0 picked=185 executed=185 passed=185 failed=0 skipped=0 refused=0`
(Rust baseline before rewrite: `cargo clippy --workspace --all-targets -- -D warnings` exit 0 on `06acbf7`.)

## Partial WIP saved in a separate commit (`src/tools/` only)

An interrupted 24-item `agent_swarm` completed the 4 items above; `tools-local`, `tools-bash`, `tools-web`, `tools-skydive` agents were interrupted mid-run. Their files were already written to `$MAIN/src/tools/` and are committed as WIP (`src/tools/local/`, `src/tools/bash/`, `src/tools/web/`, `src/tools/skydive/`):

- Whole worktree including `src/tools/` passes `blood check src` (`ok: check`) and compiles all definitions.
- Whole-suite `blood test` currently fails with exit code 2 (all 257 tests `refused`), not assertion failures: batch loading refuses C symbols declared in `src/tools/skydive/native.blood` because root `package.blood` has no `ffi.symbols` admitting them:
  `package.blood: ffi.symbols does not admit C symbol KilCancelled (named in src/tools/skydive/native.blood)` (also `KilRun`, `KilHost`, `KilAccess`, `KilPanel`, `malloc`, `free`).
- Before re-enabling `skydive/native.blood` in tests, reconcile its FFI ABI with `crates/killi/native/skydive.m`: `native.blood` uses a custom `SkydiveOutSlot` buffer protocol and exported `KilResult`/`KilCancelled`, whereas Rust's `build.rs`/`.m` calls native static lib `libkil` built from `capture.m`, `input.m`, `skydive.m`, `panel.m` with frameworks (`CoreFoundation`, `Foundation`, `AppKit`, `ApplicationServices`, `CoreGraphics`, `ImageIO`, `AVFoundation`, `Speech`, weak `ScreenCaptureKit`), `libobjc`, `clang_rt.osx` and Info.plist section linker flag. Native `.m` sources are still under `crates/killi/native/` (not moved/deleted).

## Not yet started on disk (still Rust only under `crates/`)

- `src/session/` (only stub `api.blood`), `src/live/`, `src/broker/`, `src/awake/`, `src/crash/`
- `src/mcp/`, `src/login/`, `src/skills/` (only stub `api.blood`), `src/hooks/`
- `src/memory/`, `src/snapshot/`, `src/update/`
- `src/prompt/` (`.blood` code), `src/setup/`, `src/plan/`
- `src/agent/core/`, `src/agent/subagents/`, `src/agent/modes/` (agent loop, compaction, subagents/swarm/advisor/pair, ask/todos/goal/later/skydive history injection)
- `src/tui/render/`, `src/tui/input/`, `src/tui/widgets/`, `src/tui/app/` (all TUI)
- `src/cli/` (arg parsing, USAGE, non-interactive printer, subcommands) and real `src/main.blood` wiring
- Cross-module `tools.execute` routing to bash/web/mcp/agent/skydive, skydive native archive build + `package.blood` Ffi, full `blood test` green, `blood build` release binary smoke tests.
- Rust removal (`crates/`, `Cargo.toml`, `Cargo.lock`, `.cargo/`), CI/release workflows and scripts (`scripts/frames.py`, `live_check.py`, `eval.py`, etc.) migration to Blood, README/AGENTS/RELEASING docs update. CI on the PR still runs cargo and will pass because Rust is intentionally untouched in this WIP branch.

## How to resume later

1. Check out branch:
   `git fetch origin && git worktree add .worktrees/blood feature/blood-rewrite` (or `git checkout feature/blood-rewrite` after switching away from main in main checkout).
2. Install a current Blood toolchain and check migration notes (`blood guide upgrading` / `UPGRADE.md`, `blood rewrite`). Manifest pins `0.0.23` (`BLOOD_TOOLCHAIN=local` ignores pin for local testing). Update `toolchain` and run `blood pkg update && blood pkg lock` to refresh first-party packages once on a newer Blood version.
3. Fix or isolate `src/tools/skydive/native.blood` FFI (`package.blood` `ffi.symbols` + native archive link, or correct `@export` ABI), then re-run full gates: `blood check src` and `blood test`.
4. Resume remaining subsystem ports via the swarm items listed in `docs/plans/2026-12-26-blood-rewrite.md` (Task 2 items 9–24, which never ran) plus finishing partial `src/tools/` items (5–8). Keep exclusive directory ownership and isolated `$WORK` testing per `docs/blood-porting.md`.
5. Do not delete `crates/` until every subsystem and its tests compile in Blood and read all embedded assets (`.md` prompts/guides) out into `src/` consts.
