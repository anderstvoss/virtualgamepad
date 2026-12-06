import os
from pathlib import Path
import tempfile
import unittest

from test_agent_context_trial import load, prepare

memory = load("setup-agent-memory")


@unittest.skipUnless(os.name == "posix", "POSIX directory symlinks required")
class SetupAgentMemoryTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.parent = Path(tmp.name).resolve()
        self.repo = self.parent / "repo"
        self.repo.mkdir()
        prepare.git(self.repo, "init", "-q")
        prepare.git(self.repo, "-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                    "commit", "--allow-empty", "-qm", "start")
        self.link = self.parent / "runtime memory"

    def test_linked_worktree_and_repeat_preserve_exclude_content(self):
        worktree = self.parent / "worktree"
        prepare.git(self.repo, "worktree", "add", "--detach", str(worktree))
        exclude = self.repo / ".git/info/exclude"
        exclude.write_bytes(b"# existing")
        memory.setup(worktree, self.link)
        memory.setup(worktree, self.link)
        self.assertEqual(exclude.read_bytes(), b"# existing\n/.agents/memory/\n")
        self.assertEqual(self.link.resolve(), worktree / ".agents/memory")
        (self.link / "fake").touch()
        self.assertIn(b".agents/memory/fake", prepare.git(
            worktree, "check-ignore", ".agents/memory/fake"))

    def test_refuses_existing_directory_wrong_link_and_checkout_link(self):
        self.link.mkdir()
        with self.assertRaisesRegex(ValueError, "must be preserved"):
            memory.setup(self.repo, self.link)
        alternate = self.parent / "alternate"
        alternate.symlink_to(self.link / "absent")
        with self.assertRaisesRegex(ValueError, "points elsewhere"):
            memory.setup(self.repo, alternate)
        with self.assertRaisesRegex(ValueError, "outside this checkout"):
            memory.setup(self.repo, self.repo / "runtime")
        self.assertFalse((self.repo / ".agents").exists())

    def test_refuses_symlink_in_repo_and_git_exclude(self):
        target = self.parent / "separate"
        target.mkdir()
        agents = self.repo / ".agents"
        agents.symlink_to(target)
        with self.assertRaisesRegex(ValueError, "real directories"):
            memory.setup(self.repo, self.link)
        agents.unlink()
        exclude = self.repo / ".git/info/exclude"
        separate = target / "exclude"
        exclude.rename(separate)
        exclude.symlink_to(separate)
        with self.assertRaisesRegex(ValueError, "regular file"):
            memory.setup(self.repo, self.link)
        self.assertFalse(self.link.exists())
