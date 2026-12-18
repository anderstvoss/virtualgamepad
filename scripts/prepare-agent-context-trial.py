#!/usr/bin/env python3
"""Prepare parentless A/B/C trial checkouts; does not run or isolate agents."""
import argparse
import json
import os
from pathlib import Path
import random
import re
import secrets
import subprocess
import tempfile

BASE = "82ac1bd3e88544bbded75a020be87a6b342a0efe"
MINIMAL = b"Implement the assigned task and verify the result.\n"
ROOT = Path(__file__).resolve().parents[1]
INVENTORY = ROOT / "docs" / "agent-context-audit" / "inventory.json"


def git(root, *args, data=None, env=None):
    return subprocess.check_output(
        ["git", "-C", str(root), *args], input=data, env=env
    )


def text_for_b(original):
    sections = re.findall(
        rb"(?ms)^## (?:Comprehensive Regression Testing|Controller Realization Parity)\n.*?(?=^## |\Z)",
        original,
    )
    if len(sections) != 2:
        raise ValueError("Baseline domain sections missing")
    return b"# AGENTS.md\n\n" + b"".join(sections)


def changed_paths(root, before, after):
    return set(git(root, "diff-tree", "--no-commit-id", "--name-only",
                   "--no-renames", "-r", "-z", before, after)
               .decode("utf-8").rstrip("\0").split("\0")) - {""}


def condition_commit(root, base, entries, arm):
    if arm not in ("A", "B", "C"):
        raise ValueError("Unknown condition")
    paths = {row["path"] for row in entries if row["eval"] == "ablate"
             or (arm == "C" and row["eval"] == "domain")}
    if arm == "A":
        paths.clear()
    expected = paths | ({"AGENTS.md"} if arm != "A" else set())
    original = git(root, "show", f"{base}:AGENTS.md")
    # A fresh index avoids changing the coordinator's branch or worktree.
    with tempfile.TemporaryDirectory() as directory:
        env = os.environ.copy()
        env.update({
            "GIT_INDEX_FILE": str(Path(directory) / "index"),
            "GIT_AUTHOR_NAME": "Trial",
            "GIT_AUTHOR_EMAIL": "trial@example.invalid",
            "GIT_COMMITTER_NAME": "Trial",
            "GIT_COMMITTER_EMAIL": "trial@example.invalid",
            "GIT_AUTHOR_DATE": "2000-01-01T00:00:00Z",
            "GIT_COMMITTER_DATE": "2000-01-01T00:00:00Z",
        })
        git(root, "read-tree", base, env=env)
        if paths:
            git(root, "update-index", "--force-remove", "--", *sorted(paths), env=env)
        if arm != "A":
            content = text_for_b(original) if arm == "B" else MINIMAL
            blob = git(root, "hash-object", "-w", "--stdin", data=content).decode().strip()
            git(root, "update-index", "--cacheinfo", f"100644,{blob},AGENTS.md", env=env)
        tree = git(root, "write-tree", env=env).decode().strip()
        commit = git(root, "commit-tree", tree, "-m", "Trial baseline", env=env).decode().strip()
    actual = changed_paths(root, base, commit)
    if actual != expected:
        raise ValueError(f"Unexpected treatment changes: {actual ^ expected}")
    if len(git(root, "rev-list", commit).splitlines()) != 1:
        raise ValueError("Condition commit has history")
    return commit


def fresh_checkout(source, destination, commit):
    destination.mkdir()
    git(destination, "init", "-q", "--initial-branch=work")
    # Transfer only the reachable objects of the parentless commit. No
    # clone, remote, original history, alternates, or source paths in config.
    pack = git(source, "pack-objects", "--stdout", "--revs",
               data=(commit + "\n").encode())
    git(destination, "index-pack", "--stdin", data=pack)
    git(destination, "checkout", "--detach", commit)
    if git(destination, "status", "--porcelain") or git(destination, "remote"):
        raise ValueError("Trial checkout is not clean and remote-free")
    if len(git(destination, "rev-list", "--all").splitlines()) != 1:
        raise ValueError("Trial checkout contains unexpected history")


def prepare(source, output, entries, base=BASE):
    if output.exists():
        raise ValueError("Output must not exist")
    if output.is_relative_to(source):
        raise ValueError("Output must be outside the source checkout")
    output.mkdir()
    manifest = []
    arms = [arm for arm in ("A", "B", "C") for _ in range(3)]
    random.SystemRandom().shuffle(arms)
    commits = {arm: condition_commit(source, base, entries, arm) for arm in set(arms)}
    for arm in arms:
        run_id = secrets.token_hex(12)
        fresh_checkout(source, output / run_id, commits[arm])
        manifest.append({"id": run_id, "arm": arm, "commit": commits[arm]})
    # The manifest belongs to the coordinator, never the worker or judge.
    return manifest


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--manifest", required=True, type=Path)
    args = parser.parse_args()
    output = args.output.resolve()
    manifest = args.manifest.resolve()
    if manifest.exists() or manifest.is_relative_to(output) or manifest.is_relative_to(ROOT):
        parser.error("Manifest must be a new file outside both trial and source trees")
    entries = json.loads(INVENTORY.read_text(encoding="utf-8"))["files"]
    result = prepare(ROOT, output, entries)
    with manifest.open("x", encoding="utf-8") as handle:
        json.dump(result, handle, indent=2)
        handle.write("\n")
    print("Prepared nine clean checkouts; isolation and worker execution are NOT performed.")


if __name__ == "__main__":
    main()
