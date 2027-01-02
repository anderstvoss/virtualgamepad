"""Verify history scan scope without a network or a real scanner."""
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]
SCAN = ROOT / "scripts/deep-scan.sh"


class HistoryScan(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.bin = self.root / "bin"
        self.bin.mkdir()
        self.git_path = shutil.which("git")
        self.env = {
            "PATH": str(self.bin) + os.pathsep + os.environ["PATH"],
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_CONFIG_GLOBAL": os.devnull,
            "GIT_AUTHOR_NAME": "Fixture",
            "GIT_AUTHOR_EMAIL": "fixture@example.invalid",
            "GIT_COMMITTER_NAME": "Fixture",
            "GIT_COMMITTER_EMAIL": "fixture@example.invalid",
            "GIT_TOOL": self.git_path,
        }
        self.git("init", "-q", "-b", "main")
        self.git("commit", "-qm", "base", "--allow-empty")
        self.base = self.git("rev-parse", "HEAD")
        self.git("switch", "-qc", "side")
        self.git("commit", "-qm", "side", "--allow-empty")
        self.side = self.git("rev-parse", "HEAD")
        self.git("switch", "-q", "main")
        self.git("switch", "-q", "--detach")
        self.git("commit", "-qm", "tag only", "--allow-empty")
        self.tag = self.git("rev-parse", "HEAD")
        self.git("tag", "fixture")
        self.git("switch", "-q", "main")
        self.stub("git", """
if [[ $1 == fetch ]]; then
  printf '%s\n' "$@" > fetch-args
  exit "${FETCH_STATUS:-0}"
fi
exec "$GIT_TOOL" "$@"
""")
        self.stub("gitleaks", """
printf '%s\n' "$@" > scan-args
for arg in "$@"; do
  if [[ $arg == --log-opts=* ]]; then
    "$GIT_TOOL" rev-list "${arg#*=}" > scanned
  fi
done
exit "${SCAN_STATUS:-0}"
""")

    def git(self, *args):
        return subprocess.run(
            [self.git_path, *args], cwd=self.root, env=self.env,
            check=True, text=True, capture_output=True,
        ).stdout.strip()

    def stub(self, name, body):
        path = self.bin / name
        path.write_text("#!/bin/bash\n" + body)
        path.chmod(0o700)

    def run_scan(self, **env):
        return subprocess.run(
            ["bash", str(SCAN)], cwd=self.bin, env={**self.env, **env},
            text=True, capture_output=True, check=False, timeout=10,
        )

    def test_branch_and_tag_only_commits_are_scanned_even_offline(self):
        result = self.run_scan(FETCH_STATUS="1")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.root / "fetch-args").read_text().splitlines(),
                         ["fetch", "--all", "--tags", "--prune", "--quiet"])
        self.assertEqual((self.root / "scan-args").read_text().splitlines(),
                         ["detect", "--no-banner", "--log-opts=--all"])
        self.assertEqual(set((self.root / "scanned").read_text().splitlines()),
                         {self.base, self.side, self.tag})
        self.assertEqual(self.git("rev-list", "HEAD"), self.base)

    def test_scanner_failure_is_not_a_pass(self):
        result = self.run_scan(SCAN_STATUS="19")
        self.assertEqual(result.returncode, 19)
        self.assertNotIn("deep scan PASS", result.stdout)

    def test_remote_scan_runs_on_pull_request_and_main_push(self):
        workflow = (ROOT / ".github/workflows/gitleaks-history.yml").read_text()
        triggers = re.search(r"(?m)^on:\n((?:  .+\n)+)", workflow)
        self.assertIsNotNone(triggers)
        events = triggers.group(1)
        self.assertRegex(events, r"(?m)^  pull_request:\s*$")
        self.assertRegex(events, r"(?m)^  push:\n    branches: \[main\]$")
        self.assertRegex(events, r"(?m)^  schedule:$")
        self.assertRegex(workflow, r"(?m)^          fetch-depth: 0$")
