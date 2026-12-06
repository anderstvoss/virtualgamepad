from pathlib import Path
import tempfile
import unittest

from test_agent_context_trial import load, prepare

research = load("check-protocol-research")


class ResearchTestReferenceTests(unittest.TestCase):
    def test_resolves_only_exact_methods_at_the_adopted_pin(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            prepare.git(root, "init", "-q")
            tests = root / "tests"
            tests.mkdir()
            module = tests / "test_probe.py"
            module.write_text(
                "class Example:\n    def test_present(self):\n        pass\n"
                "def test_outside():\n    pass\n", encoding="utf-8"
            )
            prepare.git(root, "add", ".")
            prepare.git(root, "-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                        "commit", "-qm", "pin")
            pin = prepare.git(root, "rev-parse", "HEAD").decode().strip()
            module.write_text(module.read_text(encoding="utf-8").replace(
                "test_present", "test_newer"), encoding="utf-8")
            prefix = "research:tests/test_probe.py::Example::"
            research.check_research_test_references(root, pin, {prefix + "test_present"})
            for reference, reason in (
                (prefix + "test_newer", "missing research test method"),
                (prefix + "test_outside", "missing research test method"),
                (prefix.replace("Example", "Other") + "test_present", "missing research test method"),
                (prefix.replace("test_probe", "test_missing") + "test_present", "unreadable"),
                ("research:tests/../test_probe.py::Example::test_present", "invalid"),
            ):
                with self.subTest(reference=reference), self.assertRaisesRegex(ValueError, reason):
                    research.check_research_test_references(root, pin, {reference})
