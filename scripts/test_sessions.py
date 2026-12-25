import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


SCRIPT = Path(__file__).with_name("sessions.py")


class SessionTests(unittest.TestCase):
    def setUp(self):
        home = tempfile.TemporaryDirectory()
        self.addCleanup(home.cleanup)
        self.project = Path(home.name, "sessions", "sample")
        self.cmd = [sys.executable, str(SCRIPT), "--home", home.name]

    def log(self, name, *entries):
        path = self.project / (name + ".jsonl")
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("".join(json.dumps(e) + "\n" for e in entries))

    def report(self, *args):
        return json.loads(subprocess.check_output(self.cmd + ["--json", *args]))

    def test_failures_before_usage(self):
        error = "error " + "x" * 160 + "\nend"
        warn = "warning " + "y" * 160 + "\nend"
        header = {"type": "session"}
        self.log("1", header, {"type": "error", "message": error})
        self.log("2", header)
        self.log("2/agent-1", {"type": "error", "message": error})
        self.log("2/task-2", {"type": "warn", "message": warn})
        self.log("2/task-3", header)
        self.log("3", header)
        report = self.report()
        parent, container = report["sessions"]
        agent, task = container["children"]
        self.assertEqual(parent["errors"], [error])
        self.assertEqual(agent["errors"], [error])
        self.assertEqual(task["warns"], [warn])
        self.assertEqual(report["models"], {})
        self.assertEqual(self.report("--since", "2030-01-01")["sessions"], [])
        text = subprocess.check_output(self.cmd, text=True)
        for log, message in [(parent, error), (agent, error), (task, warn)]:
            self.assertEqual(log["turns"], 0)
            self.assertIn(f"`sample/{log['id']}`", text)
            self.assertIn(message[:160], text)
            self.assertTrue(any(message in line for line in report["findings"]))

    def test_unknown_cache_breaks_streak_but_counts_as_first_request(self):
        for name, counts in [("1", [0, 0, 0, None, 0]), ("2", [None, 80, 90])]:
            self.log(name, *({"type": "usage", "model": name, "prompt": 100 + i, "cached": count}
                              for i, count in enumerate(counts)))
        report = self.report()
        self.assertEqual(report["sessions"][0]["miss_streak"], [])
        stats = report["models"]["2"]
        self.assertEqual(stats["turns_after_first"], 2)
        self.assertEqual(stats["cached_after_first"], 170)
        self.assertEqual(stats["prompt_after_first"], 203)

    def test_reasoning_verdict_and_fallbacks(self):
        usage = {"type": "usage", "model": "sample", "reasoning": 2, "completion": 4}
        missing = dict(usage, reasoning_kept=False)
        assistant = {"type": "message", "message": {"role": "assistant"}}
        self.log("1", missing, dict(missing, completion=3), dict(missing, completion=2),
                 dict(missing, reasoning_hidden=False), dict(missing, reasoning_hidden=True),
                 dict(usage, reasoning_kept=True), dict(usage, completion=3), assistant,
                 usage, assistant, usage, {"type": "message", "message": {"role": "assistant", "reasoning_items": [1]}})
        stats = self.report()["models"]["sample"]
        self.assertEqual(stats["billed_reasoning"], 9)
        self.assertEqual(stats["reasoning_lost"], 4)
        self.assertEqual(stats["reasoning_kept"], 2)
        self.assertEqual(stats["reasoning_all_output"], 2)
        self.assertEqual(stats["lost_no_field"], 3)

    def test_advisor_entries_count_by_stage(self):
        header = {"type": "session", "version": "0.14.1"}
        self.log("1", header, {"type": "usage", "model": "sample", "prompt": 10},
                 *({"type": "advisor", "stage": stage} for stage in ("plan", "review", "tool")),
                 {"type": "advisor"})
        self.log("2", header, {"type": "advisor", "stage": "plan"})
        sessions = self.report()["sessions"]
        self.assertEqual([s["id"] for s in sessions], ["1", "2"], "a session with only advisor requests is still listed")
        self.assertEqual(sessions[0]["advisor"], {"plan": 1, "review": 1, "tool": 1, "unknown": 1})
        self.assertIn("Advisor requests: 5 (plan 2, review 1, tool 1, unknown 1)", subprocess.check_output(self.cmd, text=True))

    def test_advisor_failure_reasons(self):
        header = {"type": "session", "version": "0.16.0"}
        self.log("1", header,
                 {"type": "advisor", "stage": "plan", "is_error": True, "error": "HTTP 404 Not Found: model_not_found"},
                 {"type": "advisor", "stage": "tool", "is_error": True, "error": "tool call instead of text"},
                 {"type": "advisor", "stage": "review", "is_error": False},
                 {"type": "advisor", "stage": "review", "is_error": True})
        self.log("2", header, {"type": "advisor", "stage": "plan", "is_error": True})
        sessions = self.report()["sessions"]
        self.assertEqual(sessions[0]["advisor_errors"], [
            ["plan", "HTTP 404 Not Found: model_not_found"],
            ["tool", "tool call instead of text"],
        ])
        self.assertEqual(sessions[1]["advisor_errors"], [])
        text = subprocess.check_output(self.cmd, text=True)
        self.assertIn("logged 2 advisor failure reason(s): plan: HTTP 404 Not Found: model_not_found; tool: tool call instead of text", text)
        self.assertNotIn("`sample/2` logged", text)


if __name__ == "__main__":
    unittest.main()
