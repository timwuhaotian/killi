import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

if __package__:
    from . import eval as harness
else:
    import eval as harness


class RunTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.task = self.root / "sample"
        (self.task / "repo").mkdir(parents=True)
        (self.task / "repo/answer").write_text("wrong")

    def attempt(self, script, check="test \"$(cat answer)\" = right"):
        spec = {"kind": "fixture", "prompt": script, "check": check}
        tools = {"killi": (lambda prompt: ["bash", "-c", prompt], harness.killi_metrics)}
        with patch.object(harness, "tool_commands", return_value=tools):
            return harness.run_one("killi", self.task, spec, self.root, "test")

    def test_missing_usage_does_not_turn_a_pass_into_zero_cost(self):
        row = self.attempt('echo right > answer; echo \'{"requests":1,"prompt_tokens":0,"cached_tokens":0,"completion_tokens":0}\'')
        self.assertTrue(row["passed"])
        self.assertIn("metrics_error", row)
        self.assertNotIn("input_fresh", row)

    def test_timeout_stops_descendants_before_check(self):
        script = "echo right > answer; echo partial; trap '' TERM; (sleep 1; echo late > answer) & wait"
        with patch.object(harness, "TIMEOUT", 0.4):
            row = self.attempt(script, "sleep 1; test \"$(cat answer)\" = right")
        self.assertTrue(row["timed_out"])
        self.assertTrue(row["check_passed"])
        self.assertFalse(row["passed"])
        self.assertIn("partial", (self.root / "killi-sample.out").read_text())

    def test_check_timeout_is_a_failed_attempt(self):
        with patch.object(harness, "CHECK_TIMEOUT", 0.2):
            row = self.attempt("echo right > answer", "sleep 2")
        self.assertEqual(row["exit_code"], 0)
        self.assertTrue(row["check_timed_out"])
        self.assertFalse(row["check_passed"])
        self.assertFalse(row["passed"])

    def test_nonzero_exit_cannot_pass_even_if_check_succeeds(self):
        row = self.attempt("echo right > answer; exit 7")
        self.assertFalse(row["passed"])
        self.assertTrue(row["check_passed"])
        self.assertEqual(row["exit_code"], 7)
        self.assertFalse(row["timed_out"])


class UsageTests(unittest.TestCase):
    def test_missing_usage_is_not_zero(self):
        for data in ({}, {"num_turns": 1, "modelUsage": {}}, {"num_turns": 1, "modelUsage": {"m": {}}}):
            with self.subTest(data=data), self.assertRaises((KeyError, ValueError)):
                harness.claude_metrics(json.dumps(data), None, None)
        with tempfile.TemporaryDirectory() as home, patch.object(Path, "home", return_value=Path(home)):
            with self.assertRaises(ValueError):
                harness.kimi_metrics("", Path("sample"), 0)
            wire = Path(home, ".kimi-code/sessions/wd_sample_1/s/agents/main/wire.jsonl")
            wire.parent.mkdir(parents=True)
            wire.write_text('{"type":"llm.request"}\n')
            with self.assertRaises(ValueError):
                harness.kimi_metrics("", Path("sample"), 0)
            wire.write_text(wire.read_text() + '{"type": "usage.record", "usage": {"inputOther": 5, "output": 2}}\n')
            self.assertEqual(harness.kimi_metrics("", Path("sample"), 0)["input_fresh"], 5)


def run_row(tool, task, passed=True, **changes):
    return dict({"tool": tool, "task": task, "version": "v2", "config_model": "provider/test", "model": "test",
                 "passed": passed, "input_fresh": 10, "input_cached": 20, "output": 5, "requests": 2,
                 "wall_s": 3, "memory_mb": 4}, **changes)


class ReportTests(unittest.TestCase):
    def generate(self, rows):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            docs = root / "docs"
            docs.mkdir()
            results = root / "results.jsonl"
            history = "".join(json.dumps(row) + "\n" for row in rows)
            results.write_text(history)
            with (patch.multiple(harness, ROOT=root, RESULTS=results),
                  patch.dict(sys.modules, chart=unittest.mock.Mock())):
                harness.report()
            self.assertEqual(results.read_text(), history)
            return json.loads((docs / "eval.json").read_text()), (docs / "eval.md").read_text()

    def test_match_task_and_repeat_before_excluding_missing_usage(self):
        rows = [run_row("killi", "a", version="v1"), run_row("killi", "a", config_model="other"),
                run_row("killi", "a", False), run_row("kimi", "a"),
                run_row("killi", "a", output=500), run_row("kimi", "a", metrics_error="missing"),
                run_row("killi", "a", output=15), run_row("kimi", "a", False, requests=6),
                run_row("kimi", "a", output=500), run_row("killi", "b")]
        report, text = self.generate(rows)
        self.assertEqual(len(report["runs"]), 8)
        summary = report["summary"]
        self.assertEqual(summary["killi"]["pass_rate"], 3 / 4)
        self.assertEqual(summary["kimi"]["pass_rate"], 3 / 4)
        killi = summary["killi"]["matched_cost"]
        kimi = summary["kimi"]["matched_cost"]
        self.assertEqual(killi["usage_runs"], 2)
        self.assertEqual(killi["raw_tokens_per_accepted_task"], 80)
        self.assertEqual(kimi["usage_runs"], 2)
        self.assertEqual(kimi["requests_per_accepted_task"], 8)
        self.assertIn("Matched", text)
        self.assertIn("2 / 4", text)

    def test_version_cost_uses_common_tasks_and_repeats(self):
        rows = [run_row("killi", "a", version="v1"), run_row("killi", "a", output=15),
                run_row("killi", "a", output=500), run_row("killi", "b", output=500)]
        report, text = self.generate(rows)
        self.assertEqual(report["summary"]["killi"]["passed"], 3)
        self.assertIn("| v2 | 1 / 3 | 1 | 45 | 2.0 |", text)

    def test_legacy_rows_preserve_order_and_known_execution_failures(self):
        missing = {"tool": "killi", "version": "v2", "task": "a", "passed": True, "timed_out": True}
        rows = [missing, run_row("killi", "a"), run_row("kimi", "a", exit_code=7)]
        report, text = self.generate(rows)
        self.assertEqual(report["summary"]["killi"]["model"], "test")
        self.assertEqual(report["summary"]["killi"]["pass_rate"], 0.5)
        self.assertEqual(report["summary"]["kimi"]["pass_rate"], 0)
        self.assertTrue(report["runs"][0]["check_passed"])
        self.assertFalse(report["runs"][0]["passed"])
        self.assertIsNone(report["summary"]["killi"]["matched_cost"]["total_raw_tokens"])
        self.assertIn("0 / 2 | 0 | N/A | N/A", text)

    def test_efficiency_includes_failures_and_only_covered_passes(self):
        rows = [run_row("killi", "a"), run_row("killi", "b", False, memory_mb=None, output=15, requests=4),
                run_row("killi", "a", metrics_error="missing"), run_row("kimi", "a", False)]
        report, text = self.generate(rows)
        killi = report["summary"]["killi"]
        self.assertEqual(killi["pass_rate"], 2 / 3)
        self.assertEqual(killi["valid_metrics"], 1)
        self.assertEqual(killi["usage_runs"], 2)
        self.assertEqual(killi["usage_passed"], 1)
        self.assertEqual(killi["total_raw_tokens"], 80)
        self.assertEqual(killi["total_requests"], 6)
        self.assertEqual(killi["raw_tokens_per_accepted_task"], 80)
        self.assertEqual(killi["requests_per_accepted_task"], 6)
        self.assertIsNone(report["summary"]["kimi"]["raw_tokens_per_accepted_task"])
        self.assertIsNone(report["summary"]["kimi"]["requests_per_accepted_task"])
        self.assertIn("N/A", text)


if __name__ == "__main__":
    unittest.main()
