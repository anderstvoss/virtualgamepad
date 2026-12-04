import contextlib
import importlib.util
import io
import os
from pathlib import Path
import subprocess
import unittest
from unittest import mock

MODULE = Path(__file__).resolve().parents[1] / "feature-matrix.py"
SPEC = importlib.util.spec_from_file_location("feature_matrix", MODULE)
matrix = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(matrix)

METADATA = {
    "workspace_members": ["pkg:a", "pkg:b", "pkg:c", "pkg:d"],
    "packages": [
        {"id": "pkg:a", "name": "pkg-a", "features": {"default": ["extra"], "extra": [], "more": []}},
        {"id": "pkg:b", "name": "pkg-b", "features": {}},
        {"id": "pkg:c", "name": "pkg-c", "features": {"default": []}},
        {"id": "pkg:d", "name": "pkg-d", "features": {"other": []}},
        {"id": "pkg:dep", "name": "dep", "features": {"feature": []}},
    ],
}
LINT = ["--", "-D", "warnings"]


class MatrixTests(unittest.TestCase):
    def test_cells(self):
        self.assertEqual(
            matrix.matrix_commands(METADATA),
            [
                ["cargo", "clippy", "--locked", "--workspace", "--all-targets", *LINT],
                ["cargo", "clippy", "--locked", "--workspace", "--all-targets", "--all-features", *LINT],
                ["cargo", "clippy", "--locked", "-p", "pkg-a", "--all-targets", "--no-default-features", *LINT],
                ["cargo", "clippy", "--locked", "-p", "pkg-a", "--all-targets", "--no-default-features", "--features", "extra", *LINT],
                ["cargo", "clippy", "--locked", "-p", "pkg-a", "--all-targets", "--no-default-features", "--features", "more", *LINT],
                ["cargo", "clippy", "--locked", "-p", "pkg-a", "--all-targets", "--all-features", *LINT],
                ["cargo", "clippy", "--locked", "-p", "pkg-d", "--all-targets", "--no-default-features", *LINT],
                ["cargo", "clippy", "--locked", "-p", "pkg-d", "--all-targets", "--no-default-features", "--features", "other", *LINT],
                ["cargo", "clippy", "--locked", "-p", "pkg-d", "--all-targets", "--all-features", *LINT],
            ],
        )

    def test_list_prints_commands_then_count(self):
        output = io.StringIO()
        with mock.patch.object(matrix, "cargo_metadata", return_value=METADATA), \
                mock.patch.object(matrix.subprocess, "run") as run, \
                contextlib.redirect_stdout(output):
            self.assertEqual(matrix.main(["--list"]), 0)
        run.assert_not_called()
        lines = output.getvalue().splitlines()
        self.assertEqual(lines[-1], "9")
        self.assertEqual(len(lines), 10)
        self.assertEqual(lines[0], "cargo clippy --locked --workspace --all-targets -- -D warnings")

    def run_main(self, args, returncodes):
        calls = []

        def fake_run(argv, check):
            calls.append((argv, os.environ.get("CARGO_TARGET_DIR")))
            return subprocess.CompletedProcess(argv, returncodes[len(calls) - 1])

        output = io.StringIO()
        with mock.patch.object(matrix, "cargo_metadata", return_value=METADATA), \
                mock.patch.object(matrix.subprocess, "run", side_effect=fake_run), \
                mock.patch.dict(os.environ, {}, clear=False), \
                contextlib.redirect_stdout(output):
            os.environ.pop("CARGO_TARGET_DIR", None)
            code = matrix.main(args)
        return code, calls, output.getvalue()

    def test_run_all_pass(self):
        code, calls, output = self.run_main([], [0] * 9)
        self.assertEqual(code, 0)
        self.assertEqual(len(calls), 9)
        self.assertIn("9 cells, 0 failed", output)

    def test_run_reports_every_failure_and_exits_nonzero(self):
        code, calls, output = self.run_main([], [0, 101, 0, 0, 0, 0, 101, 0, 0])
        self.assertEqual(code, 1)
        self.assertEqual(len(calls), 9)
        self.assertIn("9 cells, 2 failed", output)
        self.assertIn("cell 2: cargo clippy --locked --workspace --all-targets --all-features", output)
        self.assertIn("cell 7: cargo clippy --locked -p pkg-d", output)

    def test_fail_fast_stops_at_first_failure(self):
        code, calls, output = self.run_main(["--fail-fast"], [0, 101] + [0] * 7)
        self.assertEqual(code, 1)
        self.assertEqual(len(calls), 2)

    def test_target_dir_applies_to_every_cell(self):
        _, calls, _ = self.run_main(["--target-dir", "target/matrix"], [0] * 9)
        self.assertTrue(all(target == "target/matrix" for _, target in calls))


if __name__ == "__main__":
    unittest.main()
