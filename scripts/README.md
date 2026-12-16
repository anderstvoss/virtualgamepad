# scripts/

Local operator helpers. Run the examples below from the repository root.

## Historical Alpha 1 host evidence

The Alpha 1 scripts remain runnable for reproducing the historical host evidence;
they are not the Alpha 2 polish report workflow. See [Alpha 1 host runs](../docs/ALPHA1_HOST_RUNS.md).

| Script | Purpose / invocation |
|---|---|
| [alpha1-host-run.sh](alpha1-host-run.sh) | Run preflight, the host matrix, research draft generation and timing runs: `bash scripts/alpha1-host-run.sh --out OUTPUT_DIR`. Optional `--rebind` is a development-host operation. |
| [alpha1-host-matrix.py](alpha1-host-matrix.py) | Preflight without creating controllers: `python3 scripts/alpha1-host-matrix.py --family all --realization all --preflight-only`. See `--help` for individual rows and output options. |
| [alpha1-host-to-research.py](alpha1-host-to-research.py) | Convert sanitized matrix JSON to research drafts: `python3 scripts/alpha1-host-to-research.py --input MATRIX_DIR --out DRAFT_DIR`. |

## Alpha 2 polish evidence

See [Alpha 2 polish cleanup](../docs/ALPHA2_POLISH_CLEANUP.md) for the operator procedure.

| Script / data | Purpose / invocation |
|---|---|
| [alpha2-polish-report.py](alpha2-polish-report.py) | Validate reviewed receipts against the matrix and a full revision SHA, then print a status/count table: `python3 scripts/alpha2-polish-report.py ATTEMPT_DIR SHA`. Optional `--row-prefix cleanup2-` selects cleanup rows. This reports evidence; it does not run host tests. |
| [alpha2-polish-matrix.json](alpha2-polish-matrix.json) | Manifest of report rows, not an executable script. |

## Repository maintenance

| Script | Purpose |
|---|---|
| [feature-matrix.py](feature-matrix.py) | Run `cargo clippy -D warnings` for every feature cell CI's all-features lint skips: `python3 scripts/feature-matrix.py`. `--list` prints the cells and their count without running them; `--fail-fast` and `--target-dir DIR` are optional. |
| [cross-target-lint.py](cross-target-lint.py) | Run CI's `cross-target-lint` clippy step locally for macOS ARM64 and Windows x64: `python3 scripts/cross-target-lint.py`. Reads the target list and clippy arguments from `.github/workflows/ci.yml` at run time so it mirrors that job, and requires both targets in `rustup target list --installed`. `--list` prints the commands and target count without running them; `--target T` (repeatable, default all), `--target-dir DIR` and `--fail-fast` are optional. |
| [deep-scan.sh](deep-scan.sh) | Full-history gitleaks across every branch and tag (`--log-opts=--all`). Run ad-hoc before publishing or merging anything that matters. The pre-commit and pre-push hooks only scan staged content and the current ref's history; this closes the un-merged-branch gap. |

The deep scan requires `gitleaks` on PATH.
