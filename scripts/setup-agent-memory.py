#!/usr/bin/env python3
"""Opt in to a local runtime's project memory link without migrating data."""
import argparse
import os
from pathlib import Path
import subprocess
import sys

IGNORE = b"/.agents/memory/"


def git_path(checkout, *args):
    raw = subprocess.check_output(["git", "-C", str(checkout), "rev-parse", *args])
    return Path(os.fsdecode(raw.removesuffix(b"\n")))


def setup(checkout, runtime):
    if os.name != "posix":
        raise ValueError("Agent memory setup requires POSIX directory symlinks")
    if not runtime.is_absolute() or runtime.name in ("", ".."):
        raise ValueError("Supply an absolute runtime link path with an existing parent directory")
    root = git_path(checkout, "--show-toplevel").resolve(strict=True)
    agents = root / ".agents"
    target = agents / "memory"
    if any(p.is_symlink() or (p.exists() and not p.is_dir()) for p in (agents, target)):
        raise ValueError("Repository memory requires real directories")
    parent = runtime.parent.resolve(strict=True)
    if not parent.is_dir() or parent.is_relative_to(root):
        raise ValueError("Runtime link parent must be a directory outside this checkout")
    link = parent / runtime.name
    if link.is_symlink():
        if link.resolve() != target:
            raise ValueError("Existing runtime link points elsewhere")
    elif link.exists():
        raise ValueError("Existing runtime path must be preserved")

    common = git_path(checkout, "--path-format=absolute", "--git-common-dir")
    exclude = common / "info" / "exclude"
    if exclude.parent.is_symlink() or exclude.is_symlink() or (
        exclude.exists() and not exclude.is_file()
    ):
        raise ValueError("Git exclude requires a regular file in the common info directory")
    current = exclude.read_bytes() if exclude.exists() else b""
    exclude.parent.mkdir(exist_ok=True)
    if IGNORE not in current.splitlines():
        with exclude.open("ab") as handle:
            if current and not current.endswith(b"\n"):
                handle.write(b"\n")
            handle.write(IGNORE + b"\n")
    target.mkdir(parents=True, exist_ok=True)
    if not link.is_symlink():
        link.symlink_to(target, target_is_directory=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runtime_link", type=Path, help="absolute path supplied by your runtime")
    args = parser.parse_args()
    try:
        setup(Path.cwd(), args.runtime_link)
    except (OSError, RuntimeError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(str(error))


if __name__ == "__main__":
    main()
