#!/usr/bin/env python3
"""Reject private agent scratch state and Python caches in the Git index."""
import subprocess
import sys


def forbidden(path):
    parts = path.casefold().split("/")
    return (
        parts[:2] == [".agents", "memory"]
        or any(part in {"__pycache__", ".pytest_cache", ".ruff_cache", ".mypy_cache"}
               for part in parts)
        or parts[-1].endswith((".pyc", ".pyo"))
    )


def main():
    tracked = subprocess.check_output(["git", "ls-files", "-z"])
    paths = tracked.decode("utf-8", errors="surrogateescape").split("\0")
    bad = sorted({path for path in paths if path and forbidden(path)})
    for path in bad:
        print(f"Forbidden tracked scratch path: {path!r}", file=sys.stderr)
    return int(bool(bad))


if __name__ == "__main__":
    sys.exit(main())
