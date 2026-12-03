#!/usr/bin/env python3
"""Reads killi's session logs and flags what is worth fixing or optimizing.

  python3 scripts/sessions.py [--home DIR] [--project TEXT] [--since YYYY-MM-DD] [--all] [--json]

Logs are ~/.killi/sessions/<project>/<time>-<pid>.jsonl (--home changes ~/.killi). For each
session it counts turns, input tokens and how much came from the cache, tool calls, repeated
calls, errors and how the session ended. A session's subagents and the tasks other sessions sent
it log beside it (<time>-<pid>/agent-N.jsonl, task-N.jsonl): their requests and tool calls count
in the per-model, tool and time totals, the table gives their share, and the findings cover them. A prompt
is what the user typed: the reminders killi stored before and after it are left out. Per model it
shows the cache hit rate and whether the reasoning the provider billed was kept. A usage entry whose
`cached` is null means the provider sent no cache field: such turns are unreported, never misses,
and the cache share covers the requests that reported one. Logs written since 0.2.16 also carry
timestamps and durations, which add the slowest requests and tools, and how often sessions ran side
by side. A request's times include the waits of the `retry` entries logged before it, so those are
taken out first; a `pacing` retry (a wait for the request's turn after rate limits) is reported
apart from the provider's own retries. Findings at the end are the things to look at first; each is
a lead to confirm in the log, not a verdict. The sessions that scripts/bench.py and scripts/eval.py
leave behind are left out unless --all is given.
"""

import argparse
import collections
import json
import os
import re
import statistics
from datetime import datetime
from pathlib import Path

REPEATED = 3  # identical tool calls in one session before it is reported
SLEPT = 120  # seconds in commands with a `sleep N` before a session is reported
LOW_CACHE = 0.5  # share of input tokens from the cache below which a model is flagged
UNREPORTED = 5  # turns with no cache field before a model is reported
STALLED = 30  # seconds a dropped request waited with no first token before it is reported
FIXED_SLEEP = re.compile(r"(?<![\w.-])sleep\s+(\d+(?:\.\d+)?)")  # a `sleep N` anywhere in a command
PACING = "pacing"  # how the reason of a wait for a request's turn after rate limits starts
MEASURING = re.compile(r"-T-(bench|eval-)")  # where bench.py and eval.py run killi: a temporary folder
IDLE_GAP = 300_000  # ms without a log line that end a stretch of activity
# Commands that move or rewrite a work tree another session may be working in.
# `git stash list`/`show` only read, so they don't count.
TREE_MOVING = re.compile(r"\bgit\s+(checkout|switch|stash(?!\s+(list|show)\b)|reset\s+--hard|clean|restore)\b")
# The refusal the peer guard (0.6.8) answers a tree-moving command with.
PEER_REFUSAL = "Not run: another killi session"
# A directory a command points at: `cd <dir>`, `git -C <dir>`, `--work-tree[=]<dir>`; the last one wins.
TARGET_DIR = re.compile(r"""(?:\bcd\s+|\s-C\s*|--work-tree[=\s]\s*)(["']?)([^\s"';&|]+)\1""")
MISS_STREAK = 3  # consecutive uncached requests on a growing prompt before it is reported
# The notes killi appends when the other sessions in a repository change (live.rs, tree_note).
PEERS_ON = ("<system-reminder>Another killi session works", "<system-reminder>Other killi sessions work")
PEERS_OFF = "<system-reminder>No other killi session works"
# A user message is stored as killi's notes, each a reminder block, a blank line, then what the
# user typed (session/replay.rs, `typed`). The oldest logs hold reminders with an escaped tag.
REMINDER, REMINDER_END = "<system-reminder>", "</system-reminder>"
LEGACY_TAG, LEGACY_END = "&lt;system-reminder>", "&lt;/system-reminder>"
LEGACY_STARTS = ("Session goal:", "The session goal is over", "You are a subagent")
LEGACY_REMINDERS = tuple(LEGACY_TAG + start for start in LEGACY_STARTS)
# A reminder that follows the prompt after a blank line: the current tag, or the escaped tag
# before a legacy reminder.
TRAILING = re.compile("\n\n(?:" + re.escape(REMINDER) + "|" + re.escape(LEGACY_TAG) + "(?:" + "|".join(map(re.escape, LEGACY_STARTS)) + "))")


def read(path):
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        try:
            yield json.loads(line)
        except json.JSONDecodeError:
            continue


def looks_failed(output):
    """For logs from before tool results kept how they ended."""
    last = output.rstrip().splitlines()[-1:] or [""]
    return last[0].startswith("[Command ") or output.startswith(("Interrupted by the user", "Interrupted before", "Could not "))


def elsewhere(command, base, cwd):
    """Whether `command` acts on a directory outside the session's folder, as a command run in a
    linked worktree does: the guard (peer_guard.rs) leaves another tree alone, so it isn't a miss."""
    targets = TARGET_DIR.findall(command)
    if not (targets and cwd):
        return False
    target = os.path.normpath(os.path.join(base or cwd, os.path.expanduser(targets[-1][1])))
    return os.path.commonpath([target, cwd]) != cwd


def parse_args(arguments):
    try:
        args = json.loads(arguments)
    except json.JSONDecodeError:
        return {}
    return args if isinstance(args, dict) else {}


def strip_reminders(text):
    """A user message without the reminder blocks in front of it, or None if it is only
    reminders (session/replay.rs, `strip_reminders`)."""
    rest = text
    while True:
        if rest.startswith(REMINDER):
            end, tag = rest.find(REMINDER_END, len(REMINDER)), REMINDER_END
        elif rest.startswith(LEGACY_REMINDERS):
            end, tag = rest.find(LEGACY_END), LEGACY_END
        else:
            break
        if end < 0:  # left open, as a compaction can cut a reminder
            return None
        rest = rest[end + len(tag):].lstrip()
    return rest or None


def typed(text):
    """What the user typed for a user message, or None when it is only reminders
    (session/replay.rs, `typed`): the reminders in front are left out, and so is a reminder
    that follows the prompt after a blank line."""
    prompt = strip_reminders(text)
    if prompt is None:
        return None
    cut = TRAILING.search(prompt)
    return prompt[:cut.start()] if cut else prompt


def analyze(path, child=False):
    """One log's numbers. A top-level session also reads its subagents' and tasks' logs into
    `children`; a child is named `<session id>/agent-N` under its session's project."""
    s = {"path": str(path), "project": path.parent.name, "id": path.stem, "models": [], "turns": 0, "prompt": 0,
         "cached": 0, "completion": 0, "max_context": 0, "tools": collections.Counter(), "tool_errors": 0, "version": None,
         "repeats": collections.Counter(), "errors": [], "warns": [], "prompts": 0, "ended": "", "request_ms": [], "first_ms": [],
         "model_first": collections.defaultdict(list),
         "tool_ms": [], "slept": [0, 0], "compactions": [], "per_model": collections.defaultdict(lambda: collections.Counter()),
         "active": [], "peer_git": [], "peer_refusals": 0, "miss_streak": [], "retries": [], "aborts": [], "unreported": [0, 0]}
    model, awaiting, calls, answered, sleeping, peers = None, None, {}, set(), set(), False
    cwd, moving = None, {}
    streak, grew_from = 0, None
    seen_models = set()
    waiting = None  # a typed prompt no request has answered yet
    waited = 0  # ms of retry backoffs since the previous usage, error or abort entry
    for entry in read(path):
        kind = entry.get("type")
        if isinstance(entry.get("ts"), int):
            if s["active"] and entry["ts"] - s["active"][-1][1] <= IDLE_GAP:
                s["active"][-1][1] = entry["ts"]
            else:
                s["active"].append([entry["ts"], entry["ts"]])
        message = entry.get("message") if isinstance(entry.get("message"), dict) else {}
        if kind in ("session", "model"):
            model = entry.get("model") or model
            cwd = entry.get("cwd") or cwd
            s["version"] = entry.get("version") or s["version"]
            streak, grew_from = 0, None
            if model and model not in s["models"]:
                s["models"].append(model)
        elif kind == "message":
            role = message.get("role")
            if role == "user" and isinstance(message.get("content"), str):
                content = message["content"]
                # What the user typed follows killi's reminders; a message that is only reminders
                # (a mode note, a task that exited) is no prompt.
                if prompt := typed(content):
                    s["prompts"] += 1
                    waiting = prompt
                peers = content.startswith(PEERS_ON) or (peers and not content.startswith(PEERS_OFF))
            if role == "assistant":
                kept = bool(message.get("reasoning_content") or message.get("reasoning") or message.get("reasoning_details")
                            or message.get("reasoning_items"))
                if isinstance(awaiting, str):  # logs without `reasoning_kept`: pair with this reply
                    s["per_model"][awaiting]["reasoning_lost"] += not kept
                    awaiting = None
                for call in message.get("tool_calls") or []:
                    name = call["function"]["name"]
                    calls[call["id"]] = name
                    if name == "bash":
                        command = parse_args(call["function"]["arguments"]).get("command")
                        if isinstance(command, str) and any(float(wait) >= 30 for wait in FIXED_SLEEP.findall(command)):
                            sleeping.add(call["id"])
                        if peers and isinstance(command, str) and TREE_MOVING.search(command):
                            base = parse_args(call["function"]["arguments"]).get("cwd")
                            if not elsewhere(command, base if isinstance(base, str) else None, cwd):
                                moving[call["id"]] = command[:120]
                    s["tools"][name] += 1
                    if name != "task_output":  # asking again is how a wait on a task works
                        s["repeats"][(name, call["function"]["arguments"])] += 1
            if role == "tool":
                answered.add(message.get("tool_call_id"))
                meta = entry.get("tool")
                failed = meta["is_error"] if meta else looks_failed(message.get("content") or "")
                s["tool_errors"] += bool(failed)
                if (message.get("content") or "").startswith(PEER_REFUSAL):
                    s["peer_refusals"] += 1
                elif message.get("tool_call_id") in moving:
                    s["peer_git"].append(moving[message["tool_call_id"]])
                if meta and meta.get("ms") is not None:
                    s["tool_ms"].append((meta["ms"], meta.get("name") or calls.get(message.get("tool_call_id"), "?")))
                    if message.get("tool_call_id") in sleeping and not failed:
                        s["slept"][0] += 1
                        s["slept"][1] += meta["ms"]
            s["ended"] = role or ""
        elif kind == "usage":
            waiting = None
            s["turns"] += 1
            cached = entry.get("cached")
            s["prompt"] += entry.get("prompt", 0)
            s["cached"] += cached or 0
            s["completion"] += entry.get("completion", 0)
            s["max_context"] = max(s["max_context"], entry.get("prompt", 0))
            # `cached: null` means the provider sent no cache field: whether the request read
            # from the cache is unknown, so it is neither a hit nor a miss. It counts as an
            # unreported turn, and the share of input from the cache covers the rest.
            unreported = cached is None
            if unreported:
                s["unreported"][0] += 1
                s["unreported"][1] += entry.get("prompt", 0)
            else:
                # A cache-miss streak: uncached requests on a prompt that keeps growing, the shape
                # of a provider that bills every request in full. A model switch or a compaction
                # rewrites history, so both start the count over.
                grew = grew_from is not None and entry.get("prompt", 0) > grew_from
                streak = streak + 1 if cached == 0 and grew else 0
                if streak >= MISS_STREAK:
                    s["miss_streak"].append((streak, entry.get("prompt", 0)))
                grew_from = entry.get("prompt", 0)
            # The request's own time: the retries' backoffs are taken out of both.
            ms, first = net(entry.get("ms"), waited), net(entry.get("first_token_ms"), waited)
            waited = 0
            if ms is not None:
                s["request_ms"].append(ms)
            current = entry.get("model") or model or "unknown"
            if first is not None:
                s["first_ms"].append(first)
                s["model_first"][current].append(first)
            stats = s["per_model"][current]
            stats["turns"] += 1
            stats["prompt"] += entry.get("prompt", 0)
            stats["cached"] += cached or 0
            if unreported:
                stats["turns_unreported"] += 1
                stats["prompt_unreported"] += entry.get("prompt", 0)
            # A model's first request in a session is a cache miss by construction, so the
            # share that judges a provider's cache counts only the requests after it.
            elif current in seen_models:
                stats["turns_after_first"] += 1
                stats["prompt_after_first"] += entry.get("prompt", 0)
                stats["cached_after_first"] += cached
            else:
                seen_models.add(current)
            awaiting = None
            if entry.get("reasoning", 0) > 0:
                stats["billed_reasoning"] += 1
                # `reasoning_hidden` (since 0.9.33) is the verdict; `reasoning_kept` alone
                # (since 0.4.12) only says whether reasoning arrived. Older logs exclude the
                # whole-output billing shape here, the same exclusion the agent now records.
                # `reasoning_seen` (since 0.6.8) says what the stream carried on a lost turn:
                # which field the provider used, and fields killi doesn't read.
                if "reasoning_kept" in entry:
                    lost = not entry["reasoning_kept"]
                    # New logs carry the verdict. Old logs use the same whole-output
                    # exclusion: reasoning == completion - 1 is unreliable billing metadata.
                    hidden = entry.get("reasoning_hidden")
                    all_output = (
                        not entry["reasoning_kept"]
                        and entry.get("reasoning", 0) > 0
                        and entry.get("completion", 0) > 0
                        and entry.get("reasoning") == entry.get("completion", 0) - 1
                    )
                    if hidden is None:
                        lost = lost and not all_output
                    lost = lost and hidden is True
                    stats["reasoning_lost"] += lost
                    stats["reasoning_all_output"] += all_output
                    if lost:
                        seen = entry.get("reasoning_seen") or {}
                        if seen.get("field"):
                            stats["lost_empty_field"] += 1
                        elif seen.get("unread"):
                            stats["lost_unread"] += 1
                        else:
                            stats["lost_no_field"] += 1
                else:
                    awaiting = current
        elif kind == "compaction":
            streak, grew_from = 0, None
            # A subagent's log opens with its starting history as a cause-free compaction;
            # only a real one (from compact_with) carries `cause`. A prompt taken back with Esc
            # is recorded the same way and is no compaction.
            if entry.get("cause") and "retracted" not in entry["cause"]:
                s["compactions"].append(entry["cause"])
            if "retracted" in (entry.get("cause") or {}):
                waiting = None
        elif kind == "error":
            waited = 0
            s["errors"].append(str(entry.get("message"))[:160])
            s["ended"] = "error"
        elif kind == "retry":
            # A backoff of the request in flight; the waits are taken out of the times of the
            # usage, error or abort entry that follows.
            s["retries"].append(entry)
            waited += entry.get("wait_ms") or 0
        elif kind == "abort":
            # A request dropped before it settled (since 0.8.2): Esc, or a turn abandoned.
            # `ms` without the backoffs, so a request that waited on its provider isn't a stall.
            s["aborts"].append({**entry, "ms": net(entry.get("ms"), waited)})
            waited = 0
            s["ended"] = "aborted request"
        elif kind == "warn":
            s["warns"].append(str(entry.get("message"))[:160])
    if any(i not in answered for i in calls):
        s["ended"] = "unanswered tool call"
    s["repeats"] = {f"{n} {a[:90]}": c for (n, a), c in s["repeats"].items() if c >= REPEATED}
    # The last prompt typed got no request at all: an abort entry (since 0.8.2) or nothing says
    # what happened to it. A session still waiting on its first token reads the same.
    s["unanswered"] = waiting[:80] if waiting and not child else None
    s["children"] = []
    if child:
        return s
    s["started"] = datetime.fromtimestamp(int(path.stem.split("-")[0])).strftime("%Y-%m-%d %H:%M")
    folder = path.with_suffix("")
    for log in sorted(folder.glob("agent-*.jsonl")) + sorted(folder.glob("task-*.jsonl")) if folder.is_dir() else []:
        c = analyze(log, child=True)
        if c["turns"]:
            c["project"], c["id"], c["started"] = s["project"], f"{s['id']}/{log.stem}", s["started"]
            s["children"].append(c)
    return s


def with_children(sessions):
    """The sessions and, after each, its subagents and tasks."""
    return [x for s in sessions for x in (s, *s["children"])]


def tokens(n):
    return f"{n / 1e6:.1f}M" if n >= 1e6 else f"{n / 1e3:.0f}k"


def children_cell(s):
    """A session's subagents and tasks: how many, their requests, input and cache share."""
    kids = s["children"]
    if not kids:
        return "–"
    prompt = sum(c["prompt"] for c in kids)
    return f"{len(kids)}: {sum(c['turns'] for c in kids)} req, {tokens(prompt)} in, {pct(sum(c['cached'] for c in kids), sum(reported(c) for c in kids))} cached"


def pct(part, whole):
    return f"{100 * part / whole:.0f}%" if whole else "–"


def reported(s):
    """A log's input tokens on the requests whose cache the provider reported."""
    return s["prompt"] - s["unreported"][1]


def net(ms, waited):
    """A request's duration without the retry backoffs it includes, at least 0."""
    return None if ms is None else max(ms - waited, 0)


def table(head, rows):
    out = ["| " + " | ".join(head) + " |", "|" + "---|" * len(head)]
    out += ["| " + " | ".join(str(c) for c in row) + " |" for row in rows]
    return "\n".join(out)


def findings(sessions, models, versions_of):
    found = []

    def tag(versions):
        listed = sorted(v for v in versions if v)
        return f"[v{','.join(listed)}] " if listed else ""

    for model, m in models.items():
        if m["turns_unreported"] >= UNREPORTED:
            found.append(f"{tag(versions_of[model])}**{model}: {m['turns_unreported']} turns carry no cache field (`cached: null`), so their cache reads are unknown.**")
        if m["turns_after_first"] >= 5 and m["cached_after_first"] / max(m["prompt_after_first"], 1) < LOW_CACHE:
            found.append(f"{tag(versions_of[model])}**{model}: only {pct(m['cached_after_first'], m['prompt_after_first'])} of input came from the cache over {m['turns_after_first']} turns past each session's first.** "
                         "Probe the provider with `scripts/probe.py cache`.")
        if m["billed_reasoning"] and m["reasoning_lost"] == m["billed_reasoning"]:
            split = ", ".join(filter(None, [
                f"{m['lost_no_field']} with no reasoning field" if m["lost_no_field"] else "",
                f"{m['lost_empty_field']} with an empty field" if m["lost_empty_field"] else "",
                f"{m['lost_unread']} carrying unread stream fields" if m["lost_unread"] else "",
            ]))
            found.append(f"{tag(versions_of[model])}**{model}: reasoning was billed on {m['billed_reasoning']} turns but never kept.** "
                         + (f"Lost turns: {split}. " if split else "")
                         + "Probe with `scripts/probe.py stream` and `responses`; a provider that hides it on chat/completions may return "
                         "it on the Responses API (`type = \"openai_responses\"`).")
    for s in with_children(sessions):
        name = f"{s['project'][-24:]}/{s['id']}"
        who = tag([s["version"]])
        if s["unanswered"]:
            found.append(f"{who}`{name}` ended on a prompt no request answered (“{s['unanswered']}”): the turn was dropped before its "
                         "first reply, or the session was closed waiting. An `abort` entry (since 0.8.2) says how long it waited.")
        for call, count in s["repeats"].items():
            found.append(f"{who}`{name}` made `{call}` {count} times.")
        count, ms = s["slept"]
        if ms >= SLEPT * 1000:
            found.append(f"{who}`{name}` spent {ms / 1000:.0f}s in {count} commands with a fixed `sleep`: it waits the full time "
                         "however soon the job ends. `task_output` with `wait` or an `until <check>; do sleep 5; done` loop ends with the job.")
        if s["miss_streak"]:
            longest, reached = max(s["miss_streak"])
            found.append(f"{who}`{name}` ran {longest} requests in a row at 0% cached while the prompt kept growing "
                         f"(reaching {reached:,} tokens): a provider shape, not noise. `scripts/probe.py cache` says which half is broken.")
        if s["peer_refusals"]:
            found.append(f"{who}`{name}` had {s['peer_refusals']} tree-moving git command(s) refused by the peer guard.")
        if len(s["compactions"]) >= 3:
            c = s["compactions"][-1]
            found.append(f"{who}`{name}` compacted {len(s['compactions'])} times (last: context {c.get('context', '?')}, "
                         f"suffix {c.get('suffix', '?')}, limit {c.get('limit', '?')}, reserve {c.get('reserve', '?')}, "
                         f"kept {c.get('kept_chars', '?')} chars and {c.get('kept_messages', 0)} newest messages): "
                         "which part kept forcing it is in the causes.")
        if s["ended"] in ("tool", "unanswered tool call"):
            found.append(f"{who}`{name}` stopped right after a tool call ({s['ended']}): interrupted, killed or stopped by the repeat breaker.")
        for error in sorted(set(s["errors"])):
            found.append(f"{who}`{name}` hit an error: {error}")
        for warn in sorted(set(s["warns"])):
            found.append(f"{who}`{name}` logged a warning: {warn}")
        paced = [r for r in s["retries"] if str(r.get("reason")).startswith(PACING)]
        retried = [r for r in s["retries"] if not str(r.get("reason")).startswith(PACING)]
        if retried:
            waits = sum(r.get("wait_ms", 0) for r in retried)
            reasons = "; ".join(sorted({str(r.get("reason"))[:140] for r in retried}))
            found.append(f"{who}`{name}` retried {len(retried)} time(s) ({waits / 1000:.0f}s of backoff): {reasons}")
        if paced:
            waits = sum(r.get("wait_ms", 0) for r in paced)
            found.append(f"{who}`{name}` paced {len(paced)} time(s), {waits / 1000:.0f}s: the provider's rate limits kept its requests waiting for their turn.")
        stalled = [a for a in s["aborts"] if a.get("first_token_ms") is None and (a.get("ms") or 0) >= STALLED * 1000]
        if stalled:
            longest = max(a["ms"] for a in stalled) / 1000
            found.append(f"{who}`{name}` dropped {len(stalled)} request(s) that had no first token after {STALLED}s or more "
                         f"(longest {longest:.0f}s): the provider stalled and the user gave up. Check its other requests' times.")
        for command in s["peer_git"]:
            found.append(f"{who}`{name}` ran `{command}` after being told another session works in its repository, in the session's own folder, "
                         "and it was not refused; versions since 0.6.8 refuse these while a peer shares the tree.")
    return found


def side_by_side(sessions):
    """Hours with a session active, hours with two or more at once, the most at once, and the
    pairs that overlapped in one project folder."""
    edges = sorted((t, d) for s in sessions for start, end in s["active"] for t, d in ((start, 1), (end, -1)))
    active = together = 0
    running = most = 0
    last = None
    for t, d in edges:
        if last is not None:
            active += (t - last) * (running >= 1)
            together += (t - last) * (running >= 2)
        running += d
        most = max(most, running)
        last = t
    pairs = 0
    for i, a in enumerate(sessions):
        for b in sessions[i + 1:]:
            pairs += a["project"] == b["project"] and any(min(e1, e2) > max(s1, s2) for s1, e1 in a["active"] for s2, e2 in b["active"])
    return active / 3.6e6, together / 3.6e6, most, pairs


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--home", default=str(Path.home() / ".killi"))
    parser.add_argument("--project", default="")
    parser.add_argument("--since", default="")
    parser.add_argument("--all", action="store_true", help="include the sessions bench.py and eval.py ran")
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args()

    logs = sorted(Path(args.home, "sessions").glob("*/*.jsonl"), key=lambda p: int(p.stem.split("-")[0]))
    logs = [p for p in logs if args.project in p.parent.name and (args.all or not MEASURING.search(p.parent.name))]
    sessions = [analyze(p) for p in logs]
    sessions = [s for s in sessions if s["turns"] and s["started"] >= args.since]
    models = collections.defaultdict(collections.Counter)
    models_first = collections.defaultdict(list)
    versions_of = collections.defaultdict(set)
    for s in with_children(sessions):
        for model, stats in s["per_model"].items():
            models[model].update(stats)
            versions_of[model].add(s["version"] or "?")
        for model, firsts in s["model_first"].items():
            models_first[model].extend(firsts)
    if args.json:
        print(json.dumps({"sessions": sessions, "models": models, "findings": findings(sessions, models, versions_of)}, indent=1))
        return

    print(f"# killi sessions: {len(sessions)} with requests, {len(logs) - len(sessions)} empty or filtered out\n")
    print(table(["started", "project", "models", "turns", "input", "cached", "max ctx", "out", "prompts", "ended", "subagents"],
                [(s["started"], s["project"][-22:], ", ".join(s["models"]), s["turns"], f"{s['prompt']:,}", pct(s["cached"], reported(s)),
                  f"{s['max_context']:,}", f"{s['completion']:,}", s["prompts"], s["ended"], children_cell(s)) for s in sessions]))
    print("\nThe session columns count its own requests; `subagents` counts the requests of its subagents and tasks.")
    print("\n## By model (subagents included)\n")
    print(table(["model", "turns", "cached", "reasoning billed", "…and kept", "whole-output counts", "median first token"],
                [(m, c["turns"], pct(c["cached"], c["prompt"] - c["prompt_unreported"]), c["billed_reasoning"], c["billed_reasoning"] - c["reasoning_lost"],
                  c["reasoning_all_output"],
                  f"{statistics.median(models_first[m]) / 1000:.1f} s" if models_first.get(m) else "–")
                 for m, c in sorted(models.items(), key=lambda kv: -kv[1]["turns"])]))
    by_version = collections.defaultdict(lambda: [0, 0, 0])
    for s in sessions:
        row = by_version[s["version"] or "?"]
        row[0] += 1
        for x in (s, *s["children"]):
            row[1] += x["turns"]
            row[2] += x["tool_errors"]
    print("\n## By version\n")
    print(table(["version", "sessions", "turns (with subagents)", "failed tool calls"],
                [(v, *row) for v, row in sorted(by_version.items())]))
    tools, errors, by_children = collections.Counter(), 0, 0
    for s in with_children(sessions):
        tools.update(s["tools"])
        errors += s["tool_errors"]
        by_children += sum(s["tools"].values()) if "/" in s["id"] else 0
    print(f"\n## Tools\n\n{sum(tools.values())} calls ({by_children} by subagents and tasks), {errors} that failed: "
          + ", ".join(f"{n} {c}" for n, c in tools.most_common()))
    requests = [ms for s in with_children(sessions) for ms in s["request_ms"]]
    runs = sorted((ms, name) for s in with_children(sessions) for ms, name in s["tool_ms"])
    if requests:
        firsts = [ms for s in with_children(sessions) for ms in s["first_ms"]]
        line = f"\n## Time\n\nRequests: median {statistics.median(requests) / 1000:.1f} s, slowest {max(requests) / 1000:.1f} s over {len(requests)}."
        if firsts:
            line += f" First token: median {statistics.median(firsts) / 1000:.1f} s, slowest {max(firsts) / 1000:.1f} s over {len(firsts)} measured requests."
        print(line)
    if runs:
        print("Slowest tool calls: " + ", ".join(f"{name} {ms / 1000:.1f} s" for ms, name in runs[-5:][::-1]))
    if not requests and not runs:
        print("\n(No durations: only logs from 0.2.16 on have them.)")
    active, together, most, pairs = side_by_side(sessions)
    if active:
        print(f"\n## Side by side\n\n{active:.1f} h with a session active, {together:.1f} h ({pct(together, active)}) with two or more; "
              f"at most {most} at once; {pairs} pairs overlapped in one project folder.")
    print("\n## Findings\n")
    for line in findings(sessions, models, versions_of) or ["None."]:
        print(f"- {line}")


if __name__ == "__main__":
    main()
