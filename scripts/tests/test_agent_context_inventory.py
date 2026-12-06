import os
import unittest
from pathlib import Path
import tempfile

from test_agent_context_trial import load, prepare

inventory = load("check-agent-context-inventory")


class AgentContextInventoryTests(unittest.TestCase):
    def test_tracks_blob_bytes_modes_and_unusual_paths_without_gitlink_or_untracked(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            prepare.git(root, "init", "-q")
            path = "café with spaces.md"
            (root / path).write_bytes(b"bytes\n")
            (root / "tool").write_bytes(b"run")
            prepare.git(root, "add", ".")
            prepare.git(root, "update-index", "--chmod=+x", "tool")
            prepare.git(root, "update-index", "--add", "--cacheinfo",
                        "160000," + "1" * 40 + ",submodule.md")
            before = prepare.git(root, "write-tree").decode().strip()
            (root / "untracked.md").write_bytes(b"outside the tree")
            blobs = inventory.tree_blobs(root, before)
            self.assertEqual(set(blobs), {path, "tool"})
            self.assertEqual((blobs[path]["mode"], blobs[path]["bytes"]), ("100644", 6))
            self.assertEqual((blobs["tool"]["mode"], blobs["tool"]["bytes"]), ("100755", 3))
            record = {"baseline": before, "tree": before, "count": 2, "total_bytes": 9,
                      "files": [{"path": name, **blob} for name, blob in blobs.items()]}
            self.assertEqual(inventory.verify(root, record)["total_bytes"], 9)
            record["total_bytes"] += 1
            with self.assertRaisesRegex(ValueError, "totals"):
                inventory.verify(root, record)
            if os.name == "posix":
                (root / "tab\tline\n.md").write_bytes(b"x")
                prepare.git(root, "add", "tab\tline\n.md")
                tree = prepare.git(root, "write-tree").decode().strip()
                self.assertIn("tab\tline\n.md", inventory.tree_blobs(root, tree))
                record.update(baseline=tree, tree=tree)
                with self.assertRaisesRegex(ValueError, "Missing tracked Markdown"):
                    inventory.verify(root, record)

    def test_partition_rejects_duplicate_and_missing_assignments(self):
        labels = ("fully reviewed", "partially reviewed", "ADRs and architecture",
                  "specifications", "controller documents", "active plans", "validation",
                  "historical material")
        files = [{"path": "a", "bytes": 1}]
        review = dict.fromkeys(labels, [])
        review["active plans"] = ["a"]
        self.assertEqual(inventory.batches(files, review)["active plans"]["total_bytes"], 1)
        review["validation"] = ["a"]
        with self.assertRaisesRegex(ValueError, "Duplicate"):
            inventory.batches(files, review)
        review["active plans"] = review["validation"] = []
        with self.assertRaisesRegex(ValueError, "incomplete"):
            inventory.batches(files, review)
