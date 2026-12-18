#!/usr/bin/env python3
"""Run the local agent completion checks and report each outcome."""
import argparse
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]


def checks(scripts=False, api=False, root=ROOT):
    commands = [
        (["cargo", "fmt", "--all", "--", "--check"], root),
        (["cargo", "check", "--locked", "--workspace", "--all-targets", "--all-features"], root),
        (["cargo", "clippy", "--locked", "--workspace", "--all-targets", "--all-features",
          "--", "-D", "warnings"], root),
        (["cargo", "test", "--locked", "--workspace", "--all-features"], root),
        (["gitleaks", "detect"], root),
    ]
    if api:
        commands.append(([sys.executable, "scripts/check-alpha-api.py"], root))
    if scripts:
        test_dir = root / "scripts" / "tests"
        modules = sorted(p.stem for p in test_dir.glob("test_*.py")
                         if p.name != "test_protocol_research.py")
        if not modules:
            raise ValueError("No Python script tests found")
        commands.extend([
            (["ruff", "check", "."], root),
            ([sys.executable, "-m", "unittest", *modules], test_dir),
        ])
    return commands


def run(commands):
    failed = False
    for command, cwd in commands:
        label = " ".join(command)
        print(f"Running: {label}", flush=True)
        try:
            result = subprocess.run(command, cwd=cwd, check=False)
            status = f"failed ({result.returncode})" if result.returncode else "passed"
            failed |= result.returncode != 0
        except OSError as exc:
            status = f"not run ({exc})"
            failed = True
        print(f"{label}: {status}", flush=True)
    return int(failed)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scripts", action="store_true", help="also run Ruff and script tests")
    parser.add_argument("--api", action="store_true", help="also check the reviewed root API")
    args = parser.parse_args()
    return run(checks(scripts=args.scripts, api=args.api))


if __name__ == "__main__":
    sys.exit(main())
