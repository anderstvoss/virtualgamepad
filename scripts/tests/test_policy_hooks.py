"""Exercise the checked-in policy with synthetic inputs and an isolated Git index."""
import ipaddress
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]
CONFIG = Path(".pre-commit-config.yaml")
HOOK = Path(".githooks/pre-push")


def hook_fields(name):
    # Read the local hook's single-quoted regex fields without a YAML dependency.
    lines = (ROOT / CONFIG).read_text().splitlines()
    start = lines.index(f"      - id: {name}") + 1
    fields = {}
    for line in lines[start:]:
        if line.startswith("      - id:"):
            break
        match = re.fullmatch(r"        (files|entry|exclude): '(.*)'", line)
        if match:
            fields[match[1]] = re.compile(match[2])
    return fields


def selected(fields, path):
    return fields["files"].search(path) and not (
        "exclude" in fields and fields["exclude"].search(path)
    )


class PolicyPatterns(unittest.TestCase):
    def test_named_parent_does_not_block_ordinary_source(self):
        fields = hook_fields("block-private-key-files")
        for parent in ("credentials", "secrets", "id_rsa", "sample.key"):
            with self.subTest(parent=parent):
                self.assertFalse(selected(fields, f"src/{parent}/ordinary.rs"))
                self.assertTrue(selected(fields, f"src/{parent}/sample.pem"))
        for name in ("credentials.txt", "secret-note", "id_ed25519", "example.key"):
            self.assertTrue(selected(fields, f"nested/{name}"))

    def test_only_example_environment_file_is_exempt(self):
        fields = hook_fields("block-env-files")
        for prefix in ("", "nested/"):
            self.assertFalse(selected(fields, prefix + ".env.example"))
            for name in (".env", ".env.local", ".env.example.local", ".env.production"):
                self.assertTrue(selected(fields, prefix + name))
            self.assertFalse(selected(fields, prefix + "sample.env"))

    def test_machine_path_exclusions_are_exact(self):
        fields = hook_fields("block-local-paths")
        for path in (CONFIG, HOOK):
            self.assertTrue(fields["exclude"].search(str(path)))
            self.assertFalse(fields["exclude"].search(f"other/{path}"))
        synthetic = "/".join(("", "home", "sample", "project"))
        self.assertTrue(fields["entry"].search(synthetic))

    def test_storage_schemes_include_alternate_cloud_spellings(self):
        matcher = hook_fields("block-cloud-uris")["entry"]
        for scheme in ("s3", "gs", "gcs", "azure", "wasb", "wasbs", "abfs", "abfss", "oss"):
            with self.subTest(scheme=scheme):
                self.assertTrue(matcher.search(scheme + "://" + "sample-bucket"))
        self.assertFalse(matcher.search("https://" + "example.invalid"))

    def test_ipv6_loopback_is_blocked_as_a_standalone_token(self):
        matcher = hook_fields("block-local-network-targets")["entry"]
        loopback = str(ipaddress.IPv6Address(1))
        self.assertTrue(matcher.search(f"[{loopback}]"))
        self.assertTrue(matcher.search(loopback))
        self.assertFalse(matcher.search(loopback + "0"))
        self.assertFalse(matcher.search("module::item"))


class PrePushWrapper(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.bin = self.root / "bin"
        self.bin.mkdir()
        self.env = {
            "PATH": str(self.bin),
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_CONFIG_GLOBAL": os.devnull,
        }
        for name in ("bash", "git", "grep", "dirname"):
            (self.bin / name).symlink_to(shutil.which(name))
        self.git("init", "-q")
        for path in (HOOK, CONFIG):
            (self.root / path).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / path, self.root / path)
        self.stub("gitleaks", """
printf '%s\n' scan >> calls
printf '%s\n' "$@" > scan-args
exit "${SCAN_STATUS:-0}"
""")
        self.stub("pre-commit", """
printf '%s\n' runner >> calls
printf '%s\n' "$@" > runner-args
IFS= read -r line
printf '%s\n' "$line" > received
exit "${RUNNER_STATUS:-0}"
""")

    def git(self, *args):
        subprocess.run(["git", *args], cwd=self.root, env=self.env, check=True)

    def stub(self, name, body):
        path = self.bin / name
        path.write_text("#!/bin/bash\n" + body)
        path.chmod(0o700)

    def run_hook(self, *files, **env):
        for name in files:
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("synthetic source\n")
        self.git("add", "-f", "--", str(CONFIG), str(HOOK), *files)
        return subprocess.run(
            ["bash", str(HOOK), "origin", "remote with spaces"],
            cwd=self.root, env={**self.env, **env}, input="synthetic ref input\n",
            text=True, capture_output=True, timeout=10, check=False,
        )

    def test_handoff_preserves_order_arguments_and_stdin(self):
        result = self.run_hook("secrets/ordinary.rs", "nested/.env.example")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.root / "calls").read_text().splitlines(), ["scan", "runner"])
        self.assertEqual((self.root / "scan-args").read_text().splitlines(),
                         ["detect", "--source", ".", "--no-banner"])
        self.assertEqual((self.root / "runner-args").read_text().splitlines(), [
            "hook-impl", "--config=" + str(CONFIG), "--hook-type=pre-push",
            "--hook-dir", str(self.root / HOOK.parent), "--", "origin", "remote with spaces",
        ])
        self.assertEqual((self.root / "received").read_text(), "synthetic ref input\n")

    def test_scan_failure_stops_before_runner(self):
        self.assertEqual(self.run_hook(SCAN_STATUS="23").returncode, 23)
        self.assertEqual((self.root / "calls").read_text().splitlines(), ["scan"])

    def test_runner_failure_is_propagated(self):
        self.assertEqual(self.run_hook(RUNNER_STATUS="17").returncode, 17)
        self.assertEqual((self.root / "calls").read_text().splitlines(), ["scan", "runner"])

    def test_missing_runner_fails_closed(self):
        (self.bin / "pre-commit").chmod(0o600)
        result = self.run_hook()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("pre-commit", result.stderr)
        self.assertEqual((self.root / "calls").read_text().splitlines(), ["scan"])

    def test_tracked_environment_file_blocks_handoff(self):
        result = self.run_hook("nested/.env.local")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("nested/.env.local", result.stdout)
        self.assertEqual((self.root / "calls").read_text().splitlines(), ["scan"])

    def test_tracked_machine_path_blocks_handoff(self):
        (self.root / "sample.txt").write_text("/".join(("", "home", "sample", "project")))
        self.git("add", "sample.txt")
        result = self.run_hook()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("sample.txt", result.stdout)
        self.assertEqual((self.root / "calls").read_text().splitlines(), ["scan"])
