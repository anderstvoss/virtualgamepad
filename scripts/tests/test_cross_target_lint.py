import contextlib
import importlib.util
import io
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest import mock

MODULE = Path(__file__).resolve().parents[1] / "cross-target-lint.py"
SPEC = importlib.util.spec_from_file_location("cross_target_lint", MODULE)
lint = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(lint)

REAL_CI = Path(__file__).resolve().parents[2] / ".github" / "workflows" / "ci.yml"
CI_TEXT = REAL_CI.read_text(encoding="utf-8")
REAL_TARGETS = ["aarch64-apple-darwin", "x86_64-pc-windows-msvc"]
CLIPPY = [
    "cargo",
    "clippy",
    "--locked",
    "--workspace",
    "--all-targets",
    "--all-features",
    "--target",
    "$TARGET",
    "--",
    "-D",
    "warnings",
]


class CrossTargetLintTests(unittest.TestCase):
    def write_ci(self, text):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        path = Path(directory.name) / "ci.yml"
        path.write_text(text, encoding="utf-8")
        return path

    def run_main(self, args, ci_text=CI_TEXT, installed=None, returncodes=None):
        path = self.write_ci(ci_text)
        calls = []

        def fake_run(argv, check=False, env=None, **kwargs):
            calls.append((argv, None if env is None else env.get("CARGO_TARGET_DIR")))
            code = returncodes[len(calls) - 1] if returncodes is not None else 0
            return subprocess.CompletedProcess(argv, code)

        output = io.StringIO()
        errors = io.StringIO()
        with mock.patch.object(lint, "CI_PATH", path), \
                mock.patch.object(lint, "installed_targets", return_value=set(installed or REAL_TARGETS)), \
                mock.patch.object(lint.subprocess, "run", side_effect=fake_run), \
                mock.patch.dict(os.environ, {}, clear=False), \
                contextlib.redirect_stdout(output), \
                contextlib.redirect_stderr(errors):
            os.environ.pop("CARGO_TARGET_DIR", None)
            code = lint.main(args)
        return code, calls, output.getvalue(), errors.getvalue()

    def test_real_ci_parses_targets_and_clippy_arguments(self):
        targets, clippy = lint.parse_ci_file(REAL_CI)
        self.assertEqual(targets, REAL_TARGETS)
        self.assertEqual(clippy, CLIPPY)

    def test_list_prints_the_exact_ci_command_per_target(self):
        code, calls, output, _ = self.run_main(["--list"])
        self.assertEqual(code, 0)
        self.assertEqual(calls, [])
        self.assertEqual(
            output.splitlines(),
            [
                "cargo clippy --locked --workspace --all-targets --all-features "
                "--target aarch64-apple-darwin -- -D warnings",
                "cargo clippy --locked --workspace --all-targets --all-features "
                "--target x86_64-pc-windows-msvc -- -D warnings",
                "2",
            ],
        )

    def test_third_target_lists_three_commands(self):
        text = CI_TEXT.replace(
            "target: [aarch64-apple-darwin, x86_64-pc-windows-msvc]",
            "target: [aarch64-apple-darwin, x86_64-pc-windows-msvc, x86_64-unknown-linux-gnu]",
        )
        code, calls, output, _ = self.run_main(["--list"], ci_text=text)
        self.assertEqual(code, 0)
        self.assertEqual(calls, [])
        lines = output.splitlines()
        self.assertEqual(lines[-1], "3")
        self.assertEqual(len(lines), 4)
        self.assertIn("--target aarch64-apple-darwin ", lines[0] + " ")
        self.assertIn("--target x86_64-unknown-linux-gnu ", lines[2] + " ")

    def assert_parse_error(self, text, message):
        with self.assertRaises(lint.CiParseError) as raised:
            lint.parse_ci(text)
        self.assertIn("ci.yml", str(raised.exception))
        self.assertIn(message, str(raised.exception))

    def test_missing_job_fails_loudly(self):
        text = CI_TEXT.replace("  cross-target-lint:\n", "  other-lint:\n")
        self.assert_parse_error(text, "could not find job cross-target-lint")

    def test_missing_matrix_fails_loudly(self):
        text = CI_TEXT.replace(
            "      matrix:\n"
            "        target: [aarch64-apple-darwin, x86_64-pc-windows-msvc]\n",
            "",
        )
        self.assert_parse_error(text, "has no matrix: block")

    def test_changed_clippy_line_fails_loudly(self):
        text = CI_TEXT.replace(
            '--all-features --target "$TARGET"',
            '--all-features --features x --target "$TARGET"',
        )
        self.assert_parse_error(text, "clippy line changed")

    def test_later_unrelated_matrix_job_is_ignored(self):
        extra = (
            "  unrelated:\n"
            "    strategy:\n"
            "      matrix:\n"
            "        target: [x86_64-unknown-linux-gnu]\n"
        )
        text = CI_TEXT.replace("  msrv:\n", extra + "  msrv:\n", 1)
        targets, clippy = lint.parse_ci(text)
        self.assertEqual(targets, REAL_TARGETS)
        self.assertEqual(clippy, CLIPPY)

    def test_unrelated_multiline_run_before_clippy_still_parses(self):
        step = (
            "      - name: Show versions\n"
            "        run: |\n"
            "          rustc --version\n"
            "          cargo --version\n"
        )
        text = CI_TEXT.replace(
            "      - name: Clippy for target\n",
            step + "      - name: Clippy for target\n",
            1,
        )
        targets, clippy = lint.parse_ci(text)
        self.assertEqual(targets, REAL_TARGETS)
        self.assertEqual(clippy, CLIPPY)

    def test_unrelated_multiline_run_after_clippy_still_parses(self):
        step = (
            "      - name: Show versions after\n"
            "        run: |\n"
            "          rustc --version\n"
            "          cargo --version\n"
        )
        clippy_line = (
            "        run: cargo clippy --locked --workspace --all-targets "
            '--all-features --target "$TARGET" -- -D warnings\n'
        )
        text = CI_TEXT.replace(clippy_line, clippy_line + step, 1)
        targets, clippy = lint.parse_ci(text)
        self.assertEqual(targets, REAL_TARGETS)
        self.assertEqual(clippy, CLIPPY)

    def test_multiline_folded_clippy_run_fails_loudly(self):
        original = (
            "        run: cargo clippy --locked --workspace --all-targets "
            '--all-features --target "$TARGET" -- -D warnings\n'
        )
        replacement = (
            "        run: >-\n"
            "          cargo clippy --locked --workspace --all-targets "
            '--all-features --target "$TARGET" -- -D warnings\n'
        )
        text = CI_TEXT.replace(original, replacement, 1)
        self.assert_parse_error(text, "multi-line run: block")

    def test_job_before_with_its_own_matrix_target_is_ignored(self):
        extra = (
            "  unrelated-before:\n"
            "    strategy:\n"
            "      matrix:\n"
            "        target: [x86_64-unknown-linux-gnu]\n"
        )
        text = CI_TEXT.replace(
            "  cross-target-lint:\n", extra + "  cross-target-lint:\n", 1
        )
        targets, clippy = lint.parse_ci(text)
        self.assertEqual(targets, REAL_TARGETS)
        self.assertEqual(clippy, CLIPPY)

    def test_reordered_targets_still_parse(self):
        text = CI_TEXT.replace(
            "target: [aarch64-apple-darwin, x86_64-pc-windows-msvc]",
            "target: [x86_64-pc-windows-msvc, aarch64-apple-darwin]",
        )
        self.assertEqual(
            lint.parse_ci(text)[0], ["x86_64-pc-windows-msvc", "aarch64-apple-darwin"]
        )

    def test_timeout_change_still_parses(self):
        text = CI_TEXT.replace("timeout-minutes: 20", "timeout-minutes: 35")
        self.assertEqual(lint.parse_ci(text)[0], REAL_TARGETS)

    def test_unknown_target_is_an_error_listing_valid_targets(self):
        code, calls, _, errors = self.run_main(["--target", "not-a-real-target"])
        self.assertEqual(code, 2)
        self.assertEqual(calls, [])
        self.assertIn("unknown target", errors)
        for target in REAL_TARGETS:
            self.assertIn(target, errors)

    def test_missing_installed_target_prints_rustup_command_without_cargo(self):
        code, calls, _, errors = self.run_main(
            [], installed={"aarch64-apple-darwin"}
        )
        self.assertNotEqual(code, 0)
        self.assertEqual(calls, [])
        self.assertIn("rustup target add x86_64-pc-windows-msvc", errors)

    def test_one_failing_target_still_runs_the_other_and_shows_both(self):
        code, calls, output, _ = self.run_main([], returncodes=[0, 101])
        self.assertEqual(code, 1)
        self.assertEqual(len(calls), 2)
        self.assertEqual(calls[1][0][calls[1][0].index("--target") + 1], "x86_64-pc-windows-msvc")
        self.assertIn("aarch64-apple-darwin", output)
        self.assertIn("x86_64-pc-windows-msvc", output)
        self.assertIn(f"{'Target':<32} {'Result':<6} {'Time':>6}", output)
        self.assertIn("2 targets run, 1 failed", output)

    def test_fail_fast_stops_after_first_failure(self):
        code, calls, output, _ = self.run_main(["--fail-fast"], returncodes=[101])
        self.assertEqual(code, 1)
        self.assertEqual(len(calls), 1)
        self.assertIn("SKIP", output)

    def test_target_dir_is_passed_to_every_cell(self):
        _, calls, _, _ = self.run_main(["--target-dir", "target/x1/target"])
        self.assertEqual({target for _, target in calls}, {"target/x1/target"})


if __name__ == "__main__":
    unittest.main()
