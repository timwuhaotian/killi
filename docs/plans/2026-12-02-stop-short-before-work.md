# A turn that ends before any tool ran is sent back once

## Problem

Session `1796185054-74708` (`meta/muse-ember-1.0`, 0.9.34): asked to confirm a USB
stick's filesystem can be read by Linux x86, the model replied "查 U 盘文件系统格式和
Linux 兼容性。" with `finish_reason: stop` and no tool call. The turn ended; the user
had to type "继续".

`agent/ending.rs::unfinished` already sends back replies that stop where the work was
meant to start, but it reads the reply's words: a trailing colon, or intent openers
("let me", 我先， 正在， an English gerund…). A subject-less Chinese verb phrase matches
none of them. Each new phrasing or language is a new miss; decisions 83 and 87 are
earlier rounds of the same word-list growth. The fix is structural, not lexical.

## Design (approved)

Generalize the existing skill-only `UNSTARTED` branch (decision 83) to every turn:

- If a turn has made **no tool call yet** (`!called` in `turn.rs`), the reply is short
  (≤ 200 chars, existing `is_short`) and not a question, the turn does not end on it.
  As built, this covers the user's own turns (`typed`: depth 0, not a peer task or a
  wake) and not a reply continuing a cut-off long one: subagent and pair-role short
  replies are reports another agent consumes, and a continuation has already started.
  `UNSTARTED` (reworded, no longer skill-specific) asks once: start the work with a
  tool call, or confirm in one short sentence that the reply is the final answer.
- The unstarted branch fires **at most once per turn** (own flag `told_unstarted` in
  `turn.rs`): the reminder itself licenses a one-sentence confirmation, so bouncing
  that confirmation again would contradict it. If the next reply still merely
  announces a step, the existing colon/intent branches (and the shared
  `MAX_UNFINISHED = 2` budget, second time `ANNOUNCED_AGAIN`) handle it.
- Once any tool call ran, nothing changes: mid-turn stops keep the colon/intent
  heuristics, because real final answers after work are usually short too.
- No prompt, tool-list or provider change; history stays append-only (the reminder is
  a `<system-reminder>` user message, the established seam).

Evidence from all local logs (first reply of a turn, no tool call, ≤ 200 chars):
ember had 8 such replies, at least 4 clear stops ("查 U 盘…", "先只读检查两台 VPS…",
"全量执行 1→6…", plus 2 followed by the user typing "继续"). Cost when wrong: one extra
request on a genuine short zero-tool answer ("which folder" → a path); the model
re-answers in one sentence.

## Tasks

1. Failing tests first.
   - `crates/killi/src/agent/tests/units.rs`: rewrite
     `a_skill_turn_that_ends_before_any_tool_call_is_unfinished_in_any_language` —
     `unfinished("查 U 盘文件系统格式和 Linux 兼容性。", true)` is `UNSTARTED`, with
     `false` (a tool already ran) it is `None`; question and long reply stay `None`.
   - `crates/killi/src/agent/tests/turn.rs`: extend
     `a_skill_turn_that_ends_before_any_tool_call_is_asked_to_go_on_once` (or add a
     sibling): a plain (non-skill) prompt whose first reply is the ember line above,
     then a tool call, then a short answer — exactly one `UNSTARTED` between the first
     reply and the call; and a zero-tool turn of two short replies ends after the
     second (unstarted fires once, not twice).
   - Run: `cargo test --workspace unfinished` and the turn test — both fail (today the
     plain turn ends on the first reply).
2. Implement.
   - `crates/killi/src/agent/ending.rs`: reword `UNSTARTED` to not mention skills;
     rename `unfinished`'s `skill_unstarted` parameter to `unstarted`; update doc
     comments (module note, `UNSTARTED`, `unfinished`).
   - `crates/killi/src/agent/turn.rs`: drop `let skill = crate::skills::typed(user)…`;
     add `let mut told_unstarted = false;`; pass `!called && !told_unstarted` to
     `unfinished`; set `told_unstarted` when the pushed note is `UNSTARTED`; update the
     comment above `called`.
   - Run the two tests — pass.
3. Fix the test cascade: other stubbed turns that end on a short reply with no tool
   call now consume one more stub reply. Run `cargo test --workspace`; for each
   failure, add the confirmation reply the new reminder asks for (or a tool call where
   the test's point allows) and adjust message-index/count assertions. No test may be
   deleted or weakened to pass.
4. Records.
   - `docs/decisions.md`: add decision 120 (amends 83's skill-only scope) with the
     session, the log counts, the once-per-turn reasoning, and an acceptance line:
     no turn in later logs ends on a short reply with zero tool calls after an
     actionable prompt without one `UNSTARTED` in between.
   - `CHANGELOG.md`: check its convention for unreleased entries; add one if it has an
     Unreleased section, else leave it (releases cut their own notes here).
5. Verify: `cargo clippy --workspace --all-targets -- -D warnings` and
   `cargo test --workspace` green in the worktree. Live-check with a scripted provider
   is not needed (no `live.rs`/TUI change); the turn tests drive the real loop.
6. Commit per task (tests+implementation may land together where a test only compiles
   against the new signature), push `feature/stop-short-before-work`, open the PR
   against `main`. Do not merge.
