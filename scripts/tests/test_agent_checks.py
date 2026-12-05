import importlib.util
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[1]


def load(name):
    spec = importlib.util.spec_from_file_location(name, SCRIPTS / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


guard = load("check-agent-private-paths")
runner = load("check-agent-task")


class AgentChecks(unittest.TestCase):
    def test_private_paths(self):
        for path in (".agents/memory", ".agents/memory/nested/a.md",
                     ".AGENTS/MEMORY/x", "scripts/__pycache__/a",
                     "scripts/a.pyc", "scripts/a.PYO",
                     ".pytest_cache/v/cache/nodeids", "scripts/.RUFF_CACHE/a",
                     "nested/.mypy_cache/a"):
            with self.subTest(path=path):
                self.assertTrue(guard.forbidden(path))
        for path in (".agents/.gitkeep", ".agents/skills/example/SKILL.md",
                     "docs/memory.md", "scripts/cache.py",
                     "docs/.pytest_cache-notes.md", "scripts/my.pyc.txt"):
            with self.subTest(path=path):
                self.assertFalse(guard.forbidden(path))

    def test_guard_reads_index_not_worktree(self):
        with patch.object(guard.subprocess, "check_output",
                          return_value=b".agents/.gitkeep\0") as call:
            self.assertEqual(guard.main(), 0)
            call.assert_called_once_with(["git", "ls-files", "-z"])
        with patch.object(guard.subprocess, "check_output",
                          return_value=b".agents/memory/a\nb\0"):
            self.assertEqual(guard.main(), 1)

    def test_validation_plan(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            tests = root / "scripts" / "tests"
            tests.mkdir(parents=True)
            for name in ("test_b.py", "test_a.py", "test_protocol_research.py"):
                (tests / name).touch()
            commands = runner.checks(scripts=True, api=True, root=root)
            self.assertEqual(len(commands), 8)
            self.assertIn("--workspace", commands[1][0])
            self.assertEqual(commands[-1][0][-2:], ["test_a", "test_b"])
            self.assertEqual(commands[-1][1], tests)
            self.assertEqual(len(runner.checks(root=root)), 5)

    def test_validation_reports_failure_and_continues(self):
        commands = [(["first"], SCRIPTS), (["second"], SCRIPTS),
                    (["third"], SCRIPTS)]
        with patch.object(runner.subprocess, "run", side_effect=[
            OSError("missing"),
            subprocess.CompletedProcess(["second"], 1),
            subprocess.CompletedProcess(["third"], 0),
        ]) as run:
            self.assertEqual(runner.run(commands), 1)
            self.assertEqual(run.call_count, 3)


if __name__ == "__main__":
    unittest.main()
