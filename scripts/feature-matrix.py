#!/usr/bin/env python3
"""List or run the clippy feature matrix for this workspace.

CI lints only the whole workspace with ``--all-features``. Default-feature
and partial-feature builds can still trip lints (for example
``clippy::unnecessary_wraps`` on code that is fallible only under one
feature). This script covers those cells:

* the whole workspace with default features;
* the whole workspace with all features;
* every workspace package that declares non-default features, once with no
  default features, once per declared non-default feature on its own, and
  once with all features.

``--list`` prints one command per cell and then the cell count. Without it,
every cell runs and a pass/fail table is printed; the exit status is 1 if
any cell fails.
"""

from __future__ import annotations

import argparse
import json
import os
import shlex
import subprocess
import sys
import time

LINT_ARGS = ["--", "-D", "warnings"]


def cargo_metadata() -> dict:
    output = subprocess.run(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    return json.loads(output)


def command(package: str | None, features: list[str], all_features: bool) -> list[str]:
    parts = ["cargo", "clippy", "--locked"]
    if package is None:
        parts.append("--workspace")
    else:
        parts += ["-p", package]
    parts.append("--all-targets")
    if all_features:
        parts.append("--all-features")
    elif features:
        parts += ["--no-default-features", "--features", ",".join(features)]
    elif package is not None:
        parts.append("--no-default-features")
    return parts + LINT_ARGS


def matrix_commands(metadata: dict) -> list[list[str]]:
    members = set(metadata["workspace_members"])
    commands = [command(None, [], False), command(None, [], True)]
    packages = (
        package
        for package in metadata["packages"]
        if package["id"] in members and package["features"]
    )
    for package in sorted(packages, key=lambda item: item["name"]):
        declared = sorted(feature for feature in package["features"] if feature != "default")
        if not declared:
            continue
        name = package["name"]
        commands.append(command(name, [], False))
        commands.extend(command(name, [feature], False) for feature in declared)
        commands.append(command(name, [], True))
    return commands


def run_cells(commands: list[list[str]], keep_going: bool) -> int:
    failed = []
    for number, argv in enumerate(commands, start=1):
        print(f"[{number}/{len(commands)}] {shlex.join(argv)}", flush=True)
        started = time.monotonic()
        result = subprocess.run(argv, check=False)
        seconds = time.monotonic() - started
        status = "ok" if result.returncode == 0 else f"FAIL (rc {result.returncode})"
        print(f"[{number}/{len(commands)}] {status} in {seconds:.0f}s", flush=True)
        if result.returncode != 0:
            failed.append((number, argv))
            if not keep_going:
                break
    print()
    print(f"{len(commands)} cells, {len(failed)} failed")
    for number, argv in failed:
        print(f"  cell {number}: {shlex.join(argv)}")
    return 1 if failed else 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--list",
        action="store_true",
        help="print one command per cell and the cell count, without running them",
    )
    parser.add_argument(
        "--fail-fast",
        action="store_true",
        help="stop at the first failing cell instead of running every cell",
    )
    parser.add_argument(
        "--target-dir",
        help="set CARGO_TARGET_DIR for every cell (default: cargo's own default)",
    )
    args = parser.parse_args(argv)

    commands = matrix_commands(cargo_metadata())
    if args.list:
        for entry in commands:
            print(shlex.join(entry))
        print(len(commands))
        return 0
    if args.target_dir:
        os.environ["CARGO_TARGET_DIR"] = args.target_dir
    return run_cells(commands, keep_going=not args.fail_fast)


if __name__ == "__main__":
    sys.exit(main())
