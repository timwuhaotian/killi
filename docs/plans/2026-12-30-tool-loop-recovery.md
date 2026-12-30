# Tool-loop recovery repair

## Acceptance

- Eight identical calls with unchanged output trigger the existing Repeat compaction recovery instead of stopping immediately.
- A guarded call does not execute again, and an unrelated later call cannot clear that guard.
- A stopped session resumed with a new user prompt rebuilds the guard for the repeated call.
- Parallel/batched duplicate calls retain the call that triggered recovery.
- Existing repeat thresholds, tool schemas, provider configuration, and history serialization remain unchanged.

## Non-goals

- Canonicalizing JSON arguments.
- Blocking near-duplicates or changed results.
- New limits, settings, providers, or tools.
- Release/tag creation in this PR.

## Validation ledger

| Snapshot | Scope | Command | Exit | Environment |
| --- | --- | --- | --- | --- |
| `9b5dd16` | Baseline full workspace | `cargo test --workspace --locked` | 0 | rustc/cargo from fresh worktree; 1480 unit + 6 integration tests |

## Task 1: regression tests

Files: `crates/killi/src/agent/tests/turn.rs`, `crates/killi/src/agent/tests/units.rs`

1. Add a turn test where eight identical `task_output` calls return the same result, followed by a repeated call. Run `cargo test -p killi a_natural_repeat_recovers_before_it_stops -- --nocapture`; expect red because the current code stops before compaction.
2. Add a turn test where the same repeated call is attempted after resume in the same agent and after `Session::resume`. Run `cargo test -p killi a_natural_repeat_stop_rebuilds_the_guard_on_resume -- --nocapture`; expect red because no guarded tool result exists to reconstruct from.
3. Add a batch test where duplicate calls trigger `Batch.stop` and `Batch.repeated`. Run `cargo test -p killi a_batched_repeat_remembers_the_stopping_call -- --nocapture`; expect red because normal completion never sets `Batch.repeated`.
4. Add a unit test proving an unrelated non-read call does not clear a guarded repeat and that a guarded `task_output` stops after two blocked attempts. Run `cargo test -p killi an_unrelated_call_keeps_a_repeat_guard -- --nocapture`; expect red.
5. Add a unit test proving resume selects the recorded call when long arguments share a truncated label. Run `cargo test -p killi a_resume_uses_the_call_recorded_in_the_stop_message -- --nocapture`; expect red without an untruncated call fingerprint.

## Task 2: minimal implementation

Files: `crates/killi/src/agent/dispatch.rs`, `crates/killi/src/agent/dispatch/repeat.rs`, `crates/killi/src/agent/turn.rs`

1. Add `Batch::stopped(call)` and use it for every completion path that returns a repeat stop.
2. Rebuild a resumed guard from the assistant tool-call batch preceding the latest stop marker, even when newer user messages and reminders follow it. Record an untruncated call fingerprint in new stop messages; keep legacy fallback for old logs.
3. Keep guarded entries until the next prompt clears repeat state; do not let unrelated calls remove them. Count guarded `task_output` attempts on the guard itself so the first post-recovery repeat stops.
4. Run all five focused tests and the existing repeat tests; expect green.

## Task 3: review and delivery

1. Review `git diff origin/main...HEAD`, `git diff HEAD`, and all untracked files.
2. Run `cargo test --workspace --locked` and `cargo clippy --workspace --all-targets --locked -- -D warnings`.
3. Fetch and rebase onto `origin/main`; rerun both full commands for the exact snapshot.
4. Push `feature/tool-loop-recovery`, open a PR against `main`, verify it, and remove the worktree while keeping the local branch.
