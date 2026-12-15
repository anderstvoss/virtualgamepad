#!/usr/bin/env python3
"""Run CI's cross-target clippy job locally for each of its matrix targets.

The target list and the clippy arguments are read from
``.github/workflows/ci.yml`` at run time so this script cannot drift from the
``cross-target-lint`` job. It mirrors that job's clippy step only; it does not
install the Rust toolchain, cache cargo, or add the targets for you.

``--list`` prints one command per target and then the target count. Without
it, every selected target runs and a pass/fail table is printed; the exit
status is 1 if any target fails.
"""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
import time

CI_NAME = ".github/workflows/ci.yml"
CI_PATH = Path(__file__).resolve().parents[1] / CI_NAME
JOB_NAME = "cross-target-lint"
TARGET_PLACEHOLDER = "$TARGET"
EXPECTED_CLIPPY = [
    "cargo",
    "clippy",
    "--locked",
    "--workspace",
    "--all-targets",
    "--all-features",
    "--target",
    TARGET_PLACEHOLDER,
    "--",
    "-D",
    "warnings",
]
JOB_KEY = re.compile(r"^  ([A-Za-z0-9_-]+):\s*(?:#.*)?$")
TARGET_NAME = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_.-]*$")


class CiParseError(Exception):
    """ci.yml does not contain the shape this script knows how to mirror."""


def indent(line: str) -> int:
    return len(line) - len(line.lstrip(" "))


def is_ignorable(line: str) -> bool:
    stripped = line.strip()
    return not stripped or stripped.startswith("#")


def strip_inline_comment(value: str) -> str:
    marker = value.find(" #")
    if marker != -1:
        value = value[:marker]
    return value.strip()


def block_scalar_body(lines: list[str], start: int, end: int) -> list[str]:
    """Return the body of the block scalar whose run: key is lines[start]."""
    key_indent = indent(lines[start])
    body = []
    number = start + 1
    while number < end:
        line = lines[number]
        if line.strip() and indent(line) <= key_indent:
            break
        body.append(line)
        number += 1
    return body


def job_blocks(lines: list[str]) -> dict[str, tuple[int, int]]:
    jobs_start = None
    jobs_end = len(lines)
    for number, line in enumerate(lines):
        if re.match(r"^jobs:\s*(?:#.*)?$", line):
            jobs_start = number
            break
    if jobs_start is None:
        raise CiParseError(f"{CI_NAME}: could not find a top-level jobs: mapping")
    for number in range(jobs_start + 1, len(lines)):
        line = lines[number]
        if line.strip() and indent(line) == 0 and not line.lstrip().startswith("#"):
            jobs_end = number
            break

    starts: list[tuple[str, int]] = []
    for number in range(jobs_start + 1, jobs_end):
        match = JOB_KEY.match(lines[number])
        if match:
            starts.append((match.group(1), number))
    blocks = {}
    for offset, (name, start) in enumerate(starts):
        end = starts[offset + 1][1] if offset + 1 < len(starts) else jobs_end
        blocks[name] = (start, end)
    return blocks


def parse_targets(lines: list[str], start: int, end: int) -> list[str]:
    matrix_start = None
    matrix_indent = None
    for number in range(start, end):
        line = lines[number]
        if is_ignorable(line):
            continue
        if line.strip() == "matrix:":
            matrix_start = number
            matrix_indent = indent(line)
            break
    if matrix_start is None:
        raise CiParseError(f"{CI_NAME}: job {JOB_NAME} has no matrix: block")

    matrix_end = end
    for number in range(matrix_start + 1, end):
        line = lines[number]
        if line.strip() and indent(line) <= matrix_indent:
            matrix_end = number
            break

    target_start = None
    for number in range(matrix_start + 1, matrix_end):
        line = lines[number]
        if is_ignorable(line):
            continue
        if line.strip().startswith("target:") and indent(line) == matrix_indent + 2:
            if target_start is not None:
                raise CiParseError(
                    f"{CI_NAME}: job {JOB_NAME} has more than one matrix target: entry"
                )
            target_start = number
    if target_start is None:
        raise CiParseError(
            f"{CI_NAME}: job {JOB_NAME} has no matrix target: entry (expected "
            f"{matrix_indent + 2} spaces of indentation)"
        )

    line = lines[target_start]
    value = strip_inline_comment(line.strip()[len("target:") :])
    targets: list[str] = []
    if value:
        if not (value.startswith("[") and value.endswith("]")):
            raise CiParseError(
                f"{CI_NAME}: job {JOB_NAME} matrix target: must be an inline list "
                f"([a, b]) or an indented block list; found {value!r}"
            )
        targets = [item.strip().strip("'\"") for item in value[1:-1].split(",")]
    else:
        target_indent = indent(line)
        for number in range(target_start + 1, matrix_end):
            item = lines[number]
            if is_ignorable(item):
                continue
            if indent(item) <= target_indent:
                break
            stripped = item.strip()
            if not stripped.startswith("- "):
                raise CiParseError(
                    f"{CI_NAME}: job {JOB_NAME} matrix target: block item is not a "
                    f"list entry: {stripped!r}"
                )
            targets.append(stripped[2:].strip().strip("'\""))

    if not targets or any(not target for target in targets):
        raise CiParseError(f"{CI_NAME}: job {JOB_NAME} matrix target: list is empty")
    for target in targets:
        if not TARGET_NAME.match(target):
            raise CiParseError(
                f"{CI_NAME}: job {JOB_NAME} matrix target: {target!r} is not a "
                "Rust target triple"
            )
    if len(set(targets)) != len(targets):
        raise CiParseError(f"{CI_NAME}: job {JOB_NAME} matrix target: contains duplicates")
    return targets


def parse_clippy(lines: list[str], start: int, end: int) -> list[str]:
    found: list[list[str]] = []
    number = start
    while number < end:
        line = lines[number]
        stripped = line.strip()
        if not stripped.startswith("run:"):
            number += 1
            continue
        command = stripped[len("run:") :].strip()
        if command.startswith(("|", ">")):
            body = block_scalar_body(lines, number, end)
            if "cargo clippy" in "\n".join(body):
                raise CiParseError(
                    f"{CI_NAME}: job {JOB_NAME} clippy step uses a multi-line run: "
                    "block, which this script does not parse"
                )
            number += 1 + len(body)
            continue
        if "cargo clippy" in command:
            found.append(shlex.split(command))
        number += 1
    if not found:
        raise CiParseError(f"{CI_NAME}: job {JOB_NAME} has no run: cargo clippy line")
    if len(found) > 1:
        raise CiParseError(
            f"{CI_NAME}: job {JOB_NAME} has {len(found)} run: cargo clippy lines; "
            "expected exactly one"
        )
    command = found[0]
    if command != EXPECTED_CLIPPY:
        raise CiParseError(
            f"{CI_NAME}: job {JOB_NAME} clippy line changed; expected "
            f"{shlex.join(EXPECTED_CLIPPY)!r}, found {shlex.join(command)!r}"
        )
    return command


def parse_ci(text: str) -> tuple[list[str], list[str]]:
    lines = text.splitlines()
    blocks = job_blocks(lines)
    if JOB_NAME not in blocks:
        raise CiParseError(f"{CI_NAME}: could not find job {JOB_NAME} under jobs:")
    start, end = blocks[JOB_NAME]
    return parse_targets(lines, start, end), parse_clippy(lines, start, end)


def parse_ci_file(path: Path | None = None) -> tuple[list[str], list[str]]:
    source = Path(path) if path is not None else CI_PATH
    try:
        text = source.read_text(encoding="utf-8")
    except OSError as error:
        raise CiParseError(f"{source}: could not read ci.yml: {error}") from error
    return parse_ci(text)


def command_for(clippy: list[str], target: str) -> list[str]:
    return [target if token == TARGET_PLACEHOLDER else token for token in clippy]


def installed_targets() -> set[str]:
    result = subprocess.run(
        ["rustup", "target", "list", "--installed"],
        check=False,
        capture_output=True,
        text=True,
    )
    if result.returncode != 0:
        message = result.stderr.strip() or f"exited {result.returncode}"
        raise RuntimeError(message)
    return {line.strip() for line in result.stdout.splitlines() if line.strip()}


def run_targets(
    targets: list[str], clippy: list[str], target_dir: str | None, fail_fast: bool
) -> int:
    env = os.environ.copy()
    if target_dir:
        env["CARGO_TARGET_DIR"] = target_dir

    results: list[tuple[str, int | None, float | None]] = []
    failed = False
    for target in targets:
        if failed and fail_fast:
            results.append((target, None, None))
            continue
        argv = command_for(clippy, target)
        print(shlex.join(argv), flush=True)
        started = time.monotonic()
        try:
            code = subprocess.run(argv, check=False, env=env).returncode
        except OSError as error:
            print(f"error: could not run cargo: {error}", file=sys.stderr)
            code = 127
        elapsed = time.monotonic() - started
        results.append((target, code, elapsed))
        if code != 0:
            failed = True

    print()
    print(f"{'Target':<32} {'Result':<6} {'Time':>6}")
    for target, code, elapsed in results:
        if code is None:
            print(f"{target:<32} {'SKIP':<6} {'-':>6}")
        elif code == 0:
            print(f"{target:<32} {'PASS':<6} {elapsed:.1f}s")
        else:
            print(f"{target:<32} {'FAIL':<6} {elapsed:.1f}s  (rc {code})")
    run = sum(1 for _, code, _ in results if code is not None)
    failures = sum(1 for _, code, _ in results if code not in (None, 0))
    print(f"{run} targets run, {failures} failed")
    return 1 if failures else 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "--list",
        action="store_true",
        help="print one command per target and the target count, without running them",
    )
    parser.add_argument(
        "--target",
        action="append",
        default=[],
        metavar="TARGET",
        help="run only this target (repeatable); defaults to every CI target",
    )
    parser.add_argument(
        "--target-dir",
        metavar="DIR",
        help="set CARGO_TARGET_DIR for every target (default: cargo's own default)",
    )
    parser.add_argument(
        "--fail-fast",
        action="store_true",
        help="stop at the first failing target instead of running every target",
    )
    args = parser.parse_args(argv)

    try:
        targets, clippy = parse_ci_file()
    except CiParseError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2

    if args.target:
        unknown = [target for target in args.target if target not in targets]
        if unknown:
            print(
                f"error: unknown target(s): {', '.join(unknown)}; "
                f"valid targets from {CI_NAME}: {', '.join(targets)}",
                file=sys.stderr,
            )
            return 2
        selected = [target for target in targets if target in set(args.target)]
    else:
        selected = targets

    if args.list:
        for target in selected:
            print(shlex.join(command_for(clippy, target)))
        print(len(selected))
        return 0

    try:
        installed = installed_targets()
    except (OSError, RuntimeError) as error:
        print(f"error: could not query rustup installed targets: {error}", file=sys.stderr)
        return 2
    missing = [target for target in selected if target not in installed]
    if missing:
        print(
            f"error: rustup target(s) not installed: {', '.join(missing)}",
            file=sys.stderr,
        )
        for target in missing:
            print(f"rustup target add {target}", file=sys.stderr)
        return 2

    return run_targets(selected, clippy, args.target_dir, args.fail_fast)


if __name__ == "__main__":
    sys.exit(main())
