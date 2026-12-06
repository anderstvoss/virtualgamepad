#!/usr/bin/env python3
"""Verify frozen inventory metadata and emit the remaining claim-audit batches."""
import argparse
import json
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
AUDIT = ROOT / "docs/agent-context-audit"


def git(root, *args):
    return subprocess.check_output(["git", "-C", str(root), *args])


def tree_blobs(root, revision):
    records = git(root, "ls-tree", "-r", "--long", "-z", revision)
    blobs = {}
    for record in records.split(b"\0")[:-1]:
        metadata, path = record.split(b"\t", 1)
        mode, kind, oid, size = metadata.decode("ascii").split()
        if kind == "blob":
            blobs[path.decode("utf-8", errors="surrogateescape")] = {
                "mode": mode, "blob": oid, "bytes": int(size),
            }
    return blobs


def verify(root, inventory):
    revision = inventory["baseline"]
    tree = git(root, "rev-parse", f"{revision}^{{tree}}").decode().strip()
    if tree != inventory["tree"]:
        raise ValueError("Frozen tree mismatch")
    blobs = tree_blobs(root, revision)
    annotations = {row["path"]: row for row in inventory["files"]}
    if len(annotations) != len(inventory["files"]):
        raise ValueError("Duplicate inventory paths")
    # Review supplies the selected non-Markdown files and all annotations.
    markdown = {path for path in blobs if path.endswith(".md")}
    if not markdown <= annotations.keys():
        raise ValueError(f"Missing tracked Markdown: {sorted(markdown - annotations.keys())!r}")
    rows = []
    for path, row in sorted(annotations.items()):
        blob = blobs.get(path)
        if blob is None or any(row[key] != blob[key] for key in ("blob", "bytes")):
            raise ValueError(f"Frozen blob mismatch: {path!r}")
        rows.append({"path": path, **blob})
    if totals(rows) != {key: inventory[key] for key in ("count", "total_bytes")}:
        raise ValueError("Frozen inventory totals mismatch")
    return {"baseline": revision, "tree": tree, **totals(rows), "files": rows}


def totals(rows):
    return {"count": len(rows), "total_bytes": sum(row["bytes"] for row in rows)}


def batches(files, review):
    categories = ("ADRs and architecture", "specifications", "controller documents",
                  "active plans", "validation", "historical material")
    by_path = {row["path"]: row for row in files}
    used = set()
    result = {}
    for label in ("fully reviewed", "partially reviewed", *categories):
        paths = review[label]
        if len(set(paths)) != len(paths) or used.intersection(paths):
            raise ValueError(f"Duplicate claim-audit assignment: {label}")
        if set(paths) - by_path.keys():
            raise ValueError(f"Claim-audit assignment outside inventory: {label}")
        used.update(paths)
        rows = [by_path[path] for path in sorted(paths)]
        result[label] = {**totals(rows), "paths": [row["path"] for row in rows]}
    if used != by_path.keys():
        raise ValueError("Claim-audit partition is incomplete")
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--batches", action="store_true", help="emit reviewed coverage and batches")
    args = parser.parse_args()
    metadata = verify(ROOT, json.loads((AUDIT / "inventory.json").read_text(encoding="utf-8")))
    if args.batches:
        review = json.loads((AUDIT / "claim-batches.json").read_text(encoding="utf-8"))
        metadata = batches(metadata["files"], review)
    print(json.dumps(metadata, indent=2))


if __name__ == "__main__":
    main()
