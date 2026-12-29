#!/usr/bin/env python3
"""Capability tests: runs coding tasks through killi, Kimi Code and Claude Code and compares them.

  python3 scripts/eval.py verify                  every task fails as given and passes with its solution
  python3 scripts/eval.py run [--tools killi,kimi,claude] [--tasks a,b] [--repeat N]
  python3 scripts/eval.py report                  docs/eval.md and docs/eval-{light,dark}.svg from the results

Each task in evals/tasks/<name>/ has `task.toml` (kind, prompt, check), `repo/` (the starting
files, committed to a fresh git repo in a temporary folder), `check/` (files restored before the
check runs, so a tool can't pass by editing the tests) and `solution/` (a reference answer).
A run passes when both tool and check exit 0 within their deadlines. Results are appended to evals/results.jsonl.

killi and Kimi Code run EVAL_MODEL (default mimo/mimo-v2.6-pro); Claude Code runs its default
model. Override binaries with KILLI_BIN, KIMI_BIN and CLAUDE_BIN.
"""

import argparse
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import tomllib
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TASKS = ROOT / "evals/tasks"
RESULTS = ROOT / "evals/results.jsonl"
RUNS = ROOT / "evals/runs"
MODEL = os.environ.get("EVAL_MODEL", "mimo/mimo-v2.6-pro")
TIMEOUT = 20 * 60
CHECK_TIMEOUT = 900
ENV = {k: v for k, v in os.environ.items() if k not in ("CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT")}


def binary(env_var, name):
    path = os.environ.get(env_var) or shutil.which(name)
    if not path:
        sys.exit(f"{name} not found; set {env_var}")
    return str(Path(path).resolve())


def tasks(names=None):
    found = sorted(p for p in TASKS.iterdir() if (p / "task.toml").exists())
    if names:
        found = [p for p in found if p.name in names]
    return [(p, tomllib.loads((p / "task.toml").read_text())) for p in found]


def prepare(task_dir, overlays=()):
    workdir = Path(tempfile.mkdtemp(prefix=f"eval-{task_dir.name}-"))
    shutil.copytree(task_dir / "repo", workdir, dirs_exist_ok=True)
    git = lambda *args: subprocess.run(["git", *args], cwd=workdir, check=True, capture_output=True)
    git("init", "-q", "-b", "main")
    git("-c", "user.name=eval", "-c", "user.email=eval@example.test", "add", "-A")
    git("-c", "user.name=eval", "-c", "user.email=eval@example.test", "commit", "-qm", "start")
    for overlay in overlays:
        if (task_dir / overlay).exists():
            shutil.copytree(task_dir / overlay, workdir, dirs_exist_ok=True)
    return workdir


def execute(command, workdir, timeout, env=None):
    with subprocess.Popen(command, cwd=workdir, env=env, start_new_session=True, stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
        try:
            stdout, stderr = proc.communicate(timeout=timeout)
        except (subprocess.TimeoutExpired, KeyboardInterrupt) as error:
            if proc.returncode is None:
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
            if isinstance(error, KeyboardInterrupt):
                raise
            stdout, stderr = error.stdout or b"", error.stderr or b""
            code = None
        else:
            code = proc.returncode
        return code, stdout.decode(errors="replace"), stderr.decode(errors="replace")


def check(task_dir, spec, workdir):
    if (task_dir / "check").exists():
        shutil.copytree(task_dir / "check", workdir, dirs_exist_ok=True)
    code, stdout, stderr = execute(["bash", "-c", spec["check"]], workdir, CHECK_TIMEOUT)
    if code is None:
        return None, (stdout + stderr)[-2900:] + "\nCheck timed out"
    return code == 0, (stdout + stderr)[-3000:]


def verify(names):
    ok = True
    for task_dir, spec in tasks(names):
        start, solution = prepare(task_dir), prepare(task_dir, ["solution"])
        start_passes, _ = check(task_dir, spec, start)
        solved, log = check(task_dir, spec, solution)
        shutil.rmtree(start, ignore_errors=True)
        shutil.rmtree(solution, ignore_errors=True)
        status = "ok" if start_passes is False and solved else "BROKEN"
        ok &= status == "ok"
        print(f"{status:7} {task_dir.name}: starts {'passing' if start_passes else 'failing'}, solution {'passes' if solved else 'fails'}")
        if not solved:
            print(log)
    sys.exit(0 if ok else 1)


def raw_tokens(row):
    return row["input_fresh"] + row["input_cached"] + row["output"]


def usage_valid(row):
    fields = ("requests", "input_fresh", "input_cached", "output")
    return ("metrics_error" not in row and all(type(row.get(k)) is int and row[k] >= 0 for k in fields)
            and row["requests"] > 0 and raw_tokens(row) > 0)


def require_usage(row):
    if not usage_valid(row):
        raise ValueError("Missing or invalid request/token usage")
    return row


def killi_metrics(stdout, _workdir, _started):
    report = json.loads(stdout)
    return require_usage({
        "requests": report["requests"],
        "input_fresh": report["prompt_tokens"] - report["cached_tokens"],
        "input_cached": report["cached_tokens"],
        "output": report["completion_tokens"],
        "model": MODEL.split("/")[-1],
    })


def kimi_metrics(_stdout, workdir, started):
    sessions = Path.home() / ".kimi-code/sessions"
    dirs = [d for d in sessions.glob(f"wd_{workdir.name}_*") if d.stat().st_mtime >= started - 5]
    totals = {"requests": 0, "input_fresh": 0, "input_cached": 0, "output": 0}
    for wire in (p for d in dirs for p in d.glob("*/agents/*/wire.jsonl")):
        for line in wire.read_text().splitlines():
            if not line.strip():
                continue
            event = json.loads(line)
            if event.get("type") == "llm.request":
                totals["requests"] += 1
            elif event.get("type") == "usage.record":
                usage = event["usage"]
                totals["input_fresh"] += usage["inputOther"] + usage.get("inputCacheCreation", 0)
                totals["input_cached"] += usage.get("inputCacheRead", 0)
                totals["output"] += usage["output"]
    totals["model"] = MODEL.split("/")[-1]
    return require_usage(totals)


def claude_metrics(stdout, _workdir, _started):
    report = json.loads(stdout)
    totals = {"requests": report["num_turns"], "input_fresh": 0, "input_cached": 0, "output": 0}
    for usage in report["modelUsage"].values():
        totals["input_fresh"] += usage["inputTokens"] + usage.get("cacheCreationInputTokens", 0)
        totals["input_cached"] += usage.get("cacheReadInputTokens", 0)
        totals["output"] += usage["outputTokens"]
    totals["model"] = ", ".join(report["modelUsage"])
    return require_usage(totals)


def tool_commands():
    return {
        "killi": (lambda p: [binary("KILLI_BIN", "killi"), "--json", "-m", MODEL, "-p", p], killi_metrics),

        "kimi": (lambda p: [binary("KIMI_BIN", "kimi"), "-m", MODEL, "-p", p], kimi_metrics),
        "claude": (
            lambda p: [binary("CLAUDE_BIN", "claude"), "-p", p, "--output-format", "json", "--dangerously-skip-permissions"],
            claude_metrics,
        ),
    }


def version_of(tool):
    command, _ = tool_commands()[tool]
    words = subprocess.run([command("")[0], "--version"], capture_output=True, text=True, env=ENV).stdout.split()
    return next((w for w in words if w[:1].isdigit()), "?")


def run_one(tool, task_dir, spec, log_dir, version):
    command, metrics = tool_commands()[tool]
    workdir = prepare(task_dir)
    started = time.time()
    timer = ["/usr/bin/time", "-l"] if sys.platform == "darwin" else []
    exit_code, stdout, stderr = execute([*timer, *command(spec["prompt"])], workdir, TIMEOUT, ENV)
    wall = time.time() - started
    footprint = re.search(r"(\d+)\s+peak memory footprint", stderr)
    record = {
        "tool": tool,
        "version": version,
        "config_model": "default" if tool == "claude" else MODEL,
        "task": task_dir.name,
        "kind": spec["kind"],
        "when": datetime.now().isoformat(timespec="seconds"),
        "wall_s": round(wall, 1),
        "memory_mb": round(int(footprint.group(1)) / 1048576, 1) if footprint else None,
        "timed_out": exit_code is None,
        "exit_code": exit_code,
    }
    try:
        record.update(metrics(stdout, workdir, started))
    except Exception as e:
        record["metrics_error"] = repr(e)
    passed, check_log = check(task_dir, spec, workdir)
    record["check_timed_out"] = passed is None
    record["check_passed"] = passed is True
    record["passed"] = exit_code == 0 and record["check_passed"]
    name = f"{tool}-{task_dir.name}"
    (log_dir / f"{name}.out").write_text(stdout[-200_000:])
    (log_dir / f"{name}.err").write_text(stderr[-200_000:])
    (log_dir / f"{name}.check").write_text(check_log)
    shutil.rmtree(workdir, ignore_errors=True)
    return record


def run(tools, names, repeat):
    log_dir = RUNS / datetime.now().strftime("%Y%m%d-%H%M%S")
    log_dir.mkdir(parents=True)
    versions = {tool: version_of(tool) for tool in tools}
    for _ in range(repeat):
        for task_dir, spec in tasks(names):
            for tool in tools:
                record = run_one(tool, task_dir, spec, log_dir, versions[tool])
                with RESULTS.open("a") as f:
                    f.write(json.dumps(record) + "\n")
                tokens = record["input_fresh"] + record["input_cached"] if usage_valid(record) else "N/A"
                print(f"{tool:7} {task_dir.name:22} {'PASS' if record['passed'] else 'fail'}  {record['wall_s']:6.1f}s  "
                      f"{record.get('requests', 'N/A'):>3} req  {tokens:>8} in  {record.get('memory_mb')} MB", flush=True)
    print(f"logs in {log_dir}")


def config_of(row):
    return (row.get("version", "?"), row.get("config_model") or row.get("model", "?"))


def read_results():
    rows = [json.loads(line) for line in RESULTS.read_text().splitlines() if line.strip()]
    for row in rows:
        row.setdefault("check_passed", row["passed"])
        row["passed"] = (row["passed"] and row["check_passed"] and not row.get("check_timed_out")
                         and not row.get("timed_out") and row.get("exit_code", 0) == 0)
    return rows


def latest_results(rows=None):
    if rows is None:
        rows = read_results()
    configs = {r["tool"]: config_of(r) for r in rows if "config_model" in r or "model" in r}
    latest = {}
    for row in rows:
        config = configs.get(row["tool"])
        unknown_model = "config_model" not in row and "model" not in row
        if config == config_of(row) or (unknown_model and config and config[0] == row.get("version", "?")):
            latest.setdefault((row["tool"], row["task"]), []).append(row)
    return latest


def metrics_valid(row):
    return usage_valid(row) and row.get("wall_s") is not None and row.get("memory_mb") is not None


def efficiency(runs):
    covered = [row for row in runs if usage_valid(row)]
    passed = sum(row["passed"] for row in covered)
    tokens = sum(raw_tokens(row) for row in covered) if covered else None
    requests = sum(row["requests"] for row in covered) if covered else None
    return {
        "usage_runs": len(covered),
        "usage_passed": passed,
        "total_raw_tokens": tokens,
        "total_requests": requests,
        "raw_tokens_per_accepted_task": tokens / passed if passed else None,
        "requests_per_accepted_task": requests / passed if passed else None,
    }


def matched_costs(groups):
    by_task = {}
    for name, rows in groups.items():
        for row in rows:
            by_task.setdefault(row["task"], {}).setdefault(name, []).append(row)
    matched = {name: [] for name in groups}
    for task in by_task.values():
        for repeat in zip(*(task.get(name, []) for name in groups)):
            if all(usage_valid(row) for row in repeat):
                for name, row in zip(groups, repeat):
                    matched[name].append(row)
    return {name: efficiency(rows) for name, rows in matched.items()}


def average(rows, field):
    return sum(row[field] for row in rows) / len(rows) if rows else None


def format_metric(value, spec, suffix=""):
    return "N/A" if value is None else f"{value:{spec}}{suffix}"


def cost_table(title, groups, costs, labels):
    lines = [f"| {title} | Matched / all runs | Matched passes | Raw tokens per accepted task | Requests per accepted task |",
             "|---|---|---|---|---|"]
    for key, cost in costs.items():
        lines.append(f'| {labels.get(key, key)} | {cost["usage_runs"]} / {len(groups[key])} | {cost["usage_passed"]} | '
                     f'{format_metric(cost["raw_tokens_per_accepted_task"], ",.0f")} | '
                     f'{format_metric(cost["requests_per_accepted_task"], ".1f")} |')
    return lines


def report():
    import chart

    every = read_results()
    latest = latest_results(every)
    names = ["killi", "kimi", "claude"]
    labels = {"killi": "killi", "kimi": "Kimi Code", "claude": "Claude Code"}
    task_names = sorted({task for _, task in latest})
    groups = {tool: [r for (t, _), rs in latest.items() if t == tool for r in rs] for tool in names}
    groups = {tool: runs for tool, runs in groups.items() if runs}
    matched = matched_costs(groups)
    summary = {}
    for tool, runs in groups.items():
        count = len(runs)
        valid = [r for r in runs if metrics_valid(r)]
        summary[tool] = {
            "name": labels[tool],
            "version": runs[-1].get("version", "?"),
            "model": next((r["model"] for r in reversed(runs) if r.get("model")), config_of(runs[-1])[1]),
            "runs": count,
            "passed": sum(r["passed"] for r in runs),
            "pass_rate": sum(r["passed"] for r in runs) / count,
            "valid_metrics": len(valid),
            "invalid_metrics": count - len(valid),
            "avg_wall_s": average(valid, "wall_s"),
            "avg_input": sum(r["input_fresh"] + r["input_cached"] for r in valid) / len(valid) if valid else None,
            "avg_fresh": average(valid, "input_fresh"),
            "avg_output": average(valid, "output"),
            "avg_requests": average(valid, "requests"),
            "avg_memory_mb": average(valid, "memory_mb"),
            **efficiency(runs),
            "matched_cost": matched[tool],
        }
    (ROOT / "docs/eval.json").write_text(json.dumps({"summary": summary, "runs": latest_rows(latest)}, indent=1) + "\n")
    chart.render_eval(summary)

    lines = ["# Capability tests", "",
             f"{len(task_names)} coding tasks run with `scripts/eval.py`.",
             "Both the tool and its check must exit successfully within their deadlines. The tests are restored before the check.",
             "The main report includes every repeat of each tool's latest version and model configuration.",
             "Pass rates include all runs; per-run means require complete metrics.",
             "Cost uses runs with request and token counts, even without memory data. Raw tokens are fresh and cached input plus output.",
             "Per accepted task divides totals including failed attempts by passes with usage (N/A if none). Claude requests use turns.", ""]
    lines += ["| | " + " | ".join(summary[t]["name"] for t in summary) + " |", "|---|" + "---|" * len(summary)]
    rows = [
        ("Version", lambda s: s["version"]),
        ("Model", lambda s: s["model"]),
        ("Passed", lambda s: f'{s["passed"]} / {s["runs"]}'),
        ("Valid metrics", lambda s: f'{s["valid_metrics"]} / {s["runs"]}'),
        ("Input tokens per run", lambda s: format_metric(s["avg_input"], ",.0f")),
        ("… not from cache", lambda s: format_metric(s["avg_fresh"], ",.0f")),
        ("Output tokens per run", lambda s: format_metric(s["avg_output"], ",.0f")),
        ("Requests per run", lambda s: format_metric(s["avg_requests"], ".1f")),
        ("Time per run", lambda s: format_metric(s["avg_wall_s"], ".0f", " s")),
        ("Peak memory", lambda s: format_metric(s["avg_memory_mb"], ".0f", " MB")),
        ("Runs with usage", lambda s: f'{s["usage_runs"]} / {s["runs"]}'),
        ("Passes with usage", lambda s: f'{s["usage_passed"]} / {s["passed"]}'),
        ("Total raw tokens", lambda s: format_metric(s["total_raw_tokens"], ",.0f")),
        ("Total requests", lambda s: format_metric(s["total_requests"], ",.0f")),
        ("Raw tokens per accepted task", lambda s: format_metric(s["raw_tokens_per_accepted_task"], ",.0f")),
        ("Requests per accepted task", lambda s: format_metric(s["requests_per_accepted_task"], ".1f")),
    ]
    for label, fmt in rows:
        lines.append(f"| {label} | " + " | ".join(fmt(summary[t]) for t in summary) + " |")
    lines += ["", "## Matched cost per accepted task", "",
              "Compare only the same tasks and repeats (first with first, in log order). If any tool lacks usage,",
              "that repeat is excluded for all tools. The table above includes unmatched attempts.", ""]
    lines += cost_table("Tool", groups, matched, labels)
    lines += ["", "## Per task", "", "Passed runs, mean input tokens, and mean time over records with valid metrics.", ""]
    lines += ["| Task | " + " | ".join(summary[t]["name"] for t in summary) + " |", "|---|" + "---|" * len(summary)]
    for task in task_names:
        cells = []
        for tool in summary:
            rs = latest.get((tool, task), [])
            if not rs:
                cells.append("–")
                continue
            valid = [r for r in rs if metrics_valid(r)]
            tokens = sum(r["input_fresh"] + r["input_cached"] for r in valid) / len(valid) if valid else None
            cell = f'{sum(r["passed"] for r in rs)} / {len(rs)} passed · '
            cell += f'{format_metric(tokens / 1000 if tokens is not None else None, ".0f", "k")} · '
            cell += format_metric(average(valid, "wall_s"), ".0f", " s")
            if len(valid) < len(rs):
                cell += f" · {len(rs) - len(valid)} invalid"
            cells.append(cell)
        lines.append(f"| `{task}` | " + " | ".join(cells) + " |")
    versions = {}
    for row in every:
        if row["tool"] == "killi":
            versions.setdefault(row.get("version", "?"), []).append(row)
    if len(versions) > 1:
        lines += ["", "## killi across versions", "", "Every run of killi, by version, on the tasks that version ran.", "",
                  "| Version | Passed | Input tokens per task | … not from cache | Requests per task | Time per task |", "|---|---|---|---|---|---|"]
        for version, rows in sorted(versions.items()):
            valid = [r for r in rows if metrics_valid(r)]
            tokens = sum(r["input_fresh"] + r["input_cached"] for r in valid) / len(valid) if valid else None
            lines.append(
                f"| {version} | {sum(r['passed'] for r in rows)} / {len(rows)} | "
                f"{format_metric(tokens, ',.0f')} | {format_metric(average(valid, 'input_fresh'), ',.0f')} | "
                f"{format_metric(average(valid, 'requests'), '.1f')} | "
                f"{format_metric(average(valid, 'wall_s'), '.0f', ' s')} |"
            )
        lines += ["", "Cost on repeats with usage across all versions, matched by task and log order:", ""]
        lines += cost_table("Version", versions, matched_costs(versions), {})
    lines += ["", "Peak memory is the tool's own process (macOS peak memory footprint), not the compilers or",
              "test runners it starts. Claude Code's tokens include this machine's skills, plugins and MCP",
              "servers, as configured; so do Kimi Code's.", ""]
    (ROOT / "docs/eval.md").write_text("\n".join(lines))
    print("wrote docs/eval.md, docs/eval.json and docs/eval-{light,dark}.svg")


def latest_rows(latest):
    return [dict(row, metrics_valid=metrics_valid(row)) for rows in latest.values() for row in rows]


def main():
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(dest="cmd", required=True)
    v = sub.add_parser("verify")
    v.add_argument("--tasks")
    r = sub.add_parser("run")
    r.add_argument("--tools", default="killi,kimi,claude")
    r.add_argument("--tasks")
    r.add_argument("--repeat", type=int, default=1)
    sub.add_parser("report")
    args = parser.parse_args()
    names = set(args.tasks.split(",")) if getattr(args, "tasks", None) else None
    if args.cmd == "verify":
        verify(names)
    elif args.cmd == "run":
        run(args.tools.split(","), names, args.repeat)
    else:
        sys.path.insert(0, str(ROOT / "scripts"))
        report()


if __name__ == "__main__":
    main()
