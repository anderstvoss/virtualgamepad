#!/usr/bin/env python3
"""Prepare parentless A/B/C trial checkouts; does not run or isolate agents."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import posixpath
import random
import re
import secrets
import subprocess
import tempfile

V2_BASE = "bff57d1e3d5725790d5bb539da8f07deda7e9205"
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


def fresh_checkout(source, destination, commit, *, clean_config=False):
    destination.mkdir()
    env = None
    init_args = []
    if clean_config:
        env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
        env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
        init_args.append("--template=")
    git(destination, "init", "-q", "--initial-branch=work", *init_args, env=env)
    # Transfer only the reachable objects of the parentless commit. No
    # clone, remote, original history, alternates, or source paths in config.
    pack = git(source, "pack-objects", "--stdout", "--revs",
               data=(commit + "\n").encode())
    git(destination, "index-pack", "--stdin", data=pack, env=env)
    git(destination, "checkout", "--detach", commit, env=env)
    if git(destination, "status", "--porcelain", env=env) or git(destination, "remote", env=env):
        raise ValueError("Trial checkout is not clean and remote-free")
    if len(git(destination, "rev-list", "--all", env=env).splitlines()) != 1:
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


def v2_tree(root, revision):
    entries = git(root, "ls-tree", "-z", "-r", revision).split(b"\0")[:-1]
    return dict(entry.split(b"\t", 1)[::-1] for entry in entries)


def markdown_inputs(root, revision, tree):
    """Find literal Markdown references in tracked Rust, test and script inputs."""
    compiler, evidence, other = set(), set(), set()
    for raw in tree:
        path = raw.decode("utf-8", errors="surrogateescape")
        manifest = path.startswith("acceptance/") and path.endswith(".toml")
        if not manifest and not path.endswith((".rs", ".py")):
            continue
        content = git(root, "show", f"{revision}:{path}").decode("utf-8")
        if manifest:
            evidence.update(re.findall(r'live_evidence\s*=\s*"([^"#]+[.]md)', content))
            continue
        compiler.update(
            posixpath.normpath(posixpath.join(posixpath.dirname(path), include))
            for include in re.findall(r'include_(?:str|bytes)!\s*\(\s*"([^"]+[.]md)"', content)
        )
        other.update(ref for ref in re.findall(r'(?:docs|tests)/[\w./-]+[.]md', content)
                     if ref.encode() in tree)
    missing = {path for path in compiler | evidence if path.encode() not in tree}
    if missing:
        raise ValueError(f"Required Markdown absent from baseline: {sorted(missing)!r}")
    return {"compiler": sorted(compiler), "live_evidence": sorted(evidence),
            "other_tracked_literals": sorted(other - compiler - evidence)}


def prepare_v2(source, output, base=V2_BASE):
    if output.exists() or output.is_relative_to(source):
        raise ValueError("Use a new output directory outside the source checkout")
    baseline_tree = v2_tree(source, base)
    if any(entry.startswith(b"120000 ") for entry in baseline_tree.values()):
        raise ValueError("V2 export requires review of tracked symlinks")
    inputs = markdown_inputs(source, base, baseline_tree)
    output.mkdir()
    manifest = []
    arms = list("ABC")
    random.SystemRandom().shuffle(arms)
    for arm in arms:
        commit = condition_commit(source, base, [], arm)
        tree = v2_tree(source, commit)
        root_file = b"AGENTS.md"
        if tree[root_file].split()[0] != baseline_tree[root_file].split()[0] or {
            path for path in tree.keys() | baseline_tree.keys()
            if tree.get(path) != baseline_tree.get(path)
        } != ({root_file} if arm != "A" else set()):
            raise ValueError("V2 treatment changed an unexpected tree entry or mode")
        run_id = secrets.token_hex(12)
        checkout = output / run_id / "checkout"
        checkout.parent.mkdir()
        fresh_checkout(source, checkout, commit, clean_config=True)
        if (checkout / ".git/objects/info/alternates").exists():
            raise ValueError("V2 export has object alternates")
        manifest.append({
            "id": run_id, "arm": arm, "commit": commit,
            "tree": git(source, "rev-parse", f"{commit}^{{tree}}").decode().strip(),
            "root_sha256": hashlib.sha256(git(source, "show", f"{commit}:AGENTS.md")).hexdigest(),
        })
    return {"version": 2, "base": base, "markdown_inputs": inputs, "runs": manifest}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--manifest", required=True, type=Path)
    parser.add_argument("--v2", action="store_true", help="export one root-only checkout per arm")
    args = parser.parse_args()
    output = args.output.resolve()
    manifest = args.manifest.resolve()
    if manifest.exists() or manifest.is_relative_to(output) or manifest.is_relative_to(ROOT):
        parser.error("Manifest must be a new file outside both trial and source trees")
    if args.v2:
        result = prepare_v2(ROOT, output)
    else:
        entries = json.loads(INVENTORY.read_text(encoding="utf-8"))["files"]
        result = prepare(ROOT, output, entries)
    with manifest.open("x", encoding="utf-8") as handle:
        json.dump(result, handle, indent=2)
        handle.write("\n")
    count = 3 if args.v2 else 9
    print(f"Prepared {count} clean checkouts. Isolation and worker execution require separate checks.")


if __name__ == "__main__":
    main()
