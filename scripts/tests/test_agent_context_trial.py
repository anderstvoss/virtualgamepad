import importlib.util
from pathlib import Path
import tempfile
import unittest

SCRIPTS = Path(__file__).resolve().parents[1]


def load(name):
    spec = importlib.util.spec_from_file_location(name, SCRIPTS / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


prepare = load("prepare-agent-context-trial")
score = load("score-agent-context-trial")


class ContextTrialTests(unittest.TestCase):
    def test_parentless_condition_trees_and_fresh_replicates(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "source"
            source.mkdir()
            prepare.git(source, "init", "-q", "--initial-branch=main")
            original = (b"# AGENTS.md\n\n## General Rules\nother\n\n"
                        b"## Comprehensive Regression Testing\nregression\n\n"
                        b"## Controller Realization Parity\nparity\n\n"
                        b"## Agent Memory\nscratch\n")
            for path, content in {
                "AGENTS.md": original, "domain.md": b"domain", "extra.md": b"extra",
                "shared.md": b"build input", "code.rs": b"fn main() {}",
            }.items():
                (source / path).write_bytes(content)
            prepare.git(source, "add", ".")
            prepare.git(source, "-c", "user.name=Trial", "-c",
                        "user.email=trial@example.invalid", "commit", "-qm", "base")
            base = prepare.git(source, "rev-parse", "HEAD").decode().strip()
            entries = [
                {"path": "AGENTS.md", "eval": "root"},
                {"path": "domain.md", "eval": "domain"},
                {"path": "extra.md", "eval": "ablate"},
                {"path": "shared.md", "eval": "shared"},
            ]
            output = root / "runs"
            manifest = prepare.prepare(source, output, entries, base=base)
            self.assertEqual(len(manifest), 9)
            self.assertEqual(len({run["id"] for run in manifest}), 9)
            for run in manifest:
                checkout = output / run["id"]
                arm = run["arm"]
                self.assertEqual((checkout / "extra.md").exists(), arm == "A")
                self.assertEqual((checkout / "domain.md").exists(), arm != "C")
                self.assertEqual((checkout / "code.rs").read_bytes(), b"fn main() {}")
                self.assertEqual((checkout / "shared.md").read_bytes(), b"build input")
                if arm == "A":
                    self.assertEqual((checkout / "AGENTS.md").read_bytes(), original)
                elif arm == "B":
                    self.assertEqual((checkout / "AGENTS.md").read_bytes(), prepare.text_for_b(original))
                else:
                    self.assertEqual((checkout / "AGENTS.md").read_bytes(), prepare.MINIMAL)
                self.assertEqual(len(prepare.git(checkout, "rev-list", "--all").splitlines()), 1)
                self.assertEqual(prepare.git(checkout, "remote"), b"")
            self.assertEqual(prepare.git(source, "rev-parse", "HEAD").decode().strip(), base)
            self.assertEqual(prepare.git(source, "status", "--porcelain"), b"")

    def test_v2_retains_all_non_root_blobs_modes_and_inputs(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source = root / "source"
            source.mkdir()
            prepare.git(source, "init", "-q")
            content = {
                "AGENTS.md": "# AGENTS.md\n\n## General Rules\nother\n\n"
                             "## Comprehensive Regression Testing\n"
                             "regression\n\n## Controller Realization Parity\nparity\n",
                "src/lib.rs": '#![doc = include_str!("../docs/compiler.md")]',
                "acceptance/device.toml": 'live_evidence = "docs/evidence.md#anchor"',
                "docs/compiler.md": "compiler input",
                "docs/evidence.md": "evidence",
                "docs/optional.md": "optional",
                "tool": "executable",
            }
            for name, text in content.items():
                file = source / name
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_text(text, encoding="utf-8")
            prepare.git(source, "add", ".")
            prepare.git(source, "update-index", "--chmod=+x", "tool")
            prepare.git(source, "-c", "user.name=Trial", "-c",
                        "user.email=trial@example.invalid", "commit", "-qm", "base")
            base = prepare.git(source, "rev-parse", "HEAD").decode().strip()
            output = root / "runs"
            result = prepare.prepare_v2(source, output, base)
            self.assertEqual(result["markdown_inputs"]["compiler"], ["docs/compiler.md"])
            self.assertEqual(result["markdown_inputs"]["live_evidence"], ["docs/evidence.md"])
            self.assertEqual({run["arm"] for run in result["runs"]}, set("ABC"))
            base_entries = prepare.v2_tree(source, base)
            for run in result["runs"]:
                checkout = output / run["id"] / "checkout"
                self.assertEqual(set(checkout.parent.iterdir()), {checkout})
                self.assertRegex(run["id"], r"^[0-9a-f]{24}$")
                self.assertEqual(prepare.git(checkout, "remote"), b"")
                self.assertEqual(len(prepare.git(checkout, "rev-list", "--all").splitlines()), 1)
                self.assertFalse((checkout / ".git/objects/info/alternates").exists())
                entries = prepare.v2_tree(checkout, "HEAD")
                root_entry = entries.pop(b"AGENTS.md")
                self.assertEqual(root_entry == base_entries[b"AGENTS.md"], run["arm"] == "A")
                self.assertTrue(entries[b"tool"].startswith(b"100755 "))
                self.assertEqual(
                    entries, {name: meta for name, meta in base_entries.items() if name != b"AGENTS.md"},
                )

    def observations(self):
        manifest = [{"id": f"{arm}{i}", "arm": arm} for arm in "ABC" for i in range(3)]
        observations = [
            {"id": row["id"], "isolation_verified": True, "judge_blinded": True,
             "preflight_passed": True, "hard_regression": False,
             "items": [True, True, True, True, False, False, False]}
            for row in manifest
        ]
        return manifest, observations

    def test_threshold_and_fail_closed(self):
        manifest, observations = self.observations()
        self.assertEqual(score.summarize(manifest, observations)["selected"], "C")
        for row in observations[:3]:
            row["items"][-2:] = [True, True]
        self.assertEqual(score.summarize(manifest, observations)["selected"], "A")
        for row in observations[3:6]:
            row["items"][-2:] = [True, True]
        self.assertEqual(score.summarize(manifest, observations)["selected"], "B")
        observations[0]["judge_blinded"] = False
        with self.assertRaises(ValueError):
            score.summarize(manifest, observations)
        with self.assertRaises(ValueError):
            score.summarize(manifest, observations[:-1])


if __name__ == "__main__":
    unittest.main()
