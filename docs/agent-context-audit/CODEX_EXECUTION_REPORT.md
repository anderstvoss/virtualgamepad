# VirtualGamepad agent-context audit · Codex execution

Audit date: December 5, 2026. Research branch: `research/agent-context-audit`. Source: open draft [PR #541](https://github.com/anderstvoss/virtualgamepad/pull/541).

**Mechanical closure and the remaining-inventory plan are complete. Worker execution is blocked.** The Steam and Wii historical probes each reproduced the behavioral failure on the genuine parent and passed on the reference. All three Steam treatment checkouts passed offline build, controller tests and API preflight. The available shell jail passed synthetic access checks. Shell isolation plus working hosted inference was not demonstrated. There are zero worker or judge sessions and zero scored observations.

## Status and upstream synchronization

| Phase | Status | Evidence |
| --- | --- | --- |
| 1 · Mechanical closure | COMPLETE | Verified source policy on three OSs, verified both managed hooks locally, and closed the bounded tooling and documentation items below. The typed acceptance schema migration remains a review item. |
| 2 · Proposed V2 | PARTIAL | Root-only treatment trees exported and verified. Steam discrimination and per-arm build checks passed. A Wii behavior discriminator passed its positive control. Leakage review, complete Wii held-out coverage and a runnable worker configuration remain open. |
| 3 · Unscored pilot | BLOCKED | Fresh CLI/hosted inference under worker isolation, effective instructions and telemetry could not be demonstrated. A synthetic blind bundle demonstrates the output shape. |
| 4 · Claim-audit plan | COMPLETE | 201 outstanding files partitioned without overlap. The 15 complete and two partial prior reviews are preserved. Additional claim review is deferred under the phase gate. |
| 5 · Report | COMPLETE | Consolidated report prepared on the dedicated branch. The PR comment records the exact published report commit and branch/PR verification. |

| Revision | Full SHA |
| --- | --- |
| Verified draft PR head and initial research branch | `b2c4d74d2b050c9ff3115871d035f806c03b71ce` |
| Required source ancestor | `3fc8b7bdd2bbccb2c82b06dbda959c847291a1a3` |
| Local V1 report commit | `23c0bce352b5da4b0f529a95f6851a70b78811aa` |
| GitHub-reported PR base and frozen inventory base | `5569dda151f741ce4af4134d525c0f686977e236` |
| Fetched current `origin/main` | `10560263f575f2b0838960ae200079110f395fce` |
| Mechanically tested code tip | `4582be4e1f2ef34030069528b5e678869be06e62` |
| Pre-report research tip including docs and probe | `c6ff4e8d600fe9297bb96042811ac67eeb2b5ad7` |

The remote research branch did not exist initially. It was created in an isolated worktree from the exact current PR head and published normally. The source remained the synchronization upstream because #541 is open. Main was inspected and had advanced outside that source. Before each maintenance session, fetch source, research and main and inspect their exact SHAs. Fast-forward when possible. Review any necessary non-rewriting synchronization merge, and stop on conflicts or unrelated changes that require judgment. Switch upstream to main after the prerequisite mechanical changes merge. Keep frozen trial commits, trees, recorded hashes and results independent of synchronization.

## Mechanical changes and claim mapping

| Files | Claim or behavior | Enforcement and limits |
| --- | --- | --- |
| `scripts/check-agent-context-inventory.py`, `scripts/tests/test_agent_context_inventory.py`, [claim-batches.json](claim-batches.json) | The frozen inventory is reproducible, and the remaining files can be scheduled without overlap. | NUL-delimited recursive Git tree entries supply path, mode, object ID and byte count. The baseline tree, all tracked Markdown, reviewed non-Markdown selections and exact totals are checked. Historical annotations are inputs. Tests cover non-ASCII and control characters where supported, executable mode, a gitlink, an untracked file, changed totals and invalid partitions. |
| `AGENTS.md`, `scripts/setup-agent-memory.py`, `scripts/tests/test_setup_agent_memory.py` | Memory setup is explicit and uses clone-local excludes. | The helper requires a caller-supplied absolute runtime path and existing parent, preserves existing runtime data and rejects conflicting links. Git locates the common exclude file for worktrees. Tests exercise repeat setup, worktree ignore behavior, a conflicting directory/link, and symlinked memory or exclude locations. POSIX symlinks are required. No actual user memory was inspected or migrated. The source PR's indexed-path guard enforces the tracked-file invariant. |
| `acceptance/README.md`, `scripts/check-protocol-research.py`, `scripts/tests/test_acceptance_references.py` | Explicit `research:` test references resolve at the adopted pin. | Python source is parsed at the pinned commit to verify the exact class/method declaration. Positive and negative tests cover incorrect class/method/file, paths outside the namespace, and newer working-tree content. All 16 distinct current research references resolved. This check does not run those methods or establish their coverage. |
| `docs/plans/pre-controller-buildout/IMPLEMENTATION_PLAN.md` | A live API count should not be copied into instructions. | `scripts/check-alpha-api.py` compares the reviewed snapshot and reports its current size. The approval requirement and historical Alpha 1 110-item milestone were preserved. |
| `docs/plans/pre-controller-buildout/ground-rules.md`, `docs/plans/pre-controller-buildout/16-audio-haptics-buildout.md` | Use the current required CI statuses and one local validation recipe. | GitHub's required checks govern the merge checklist. The audio plan refers to the existing completion runner with the ground rules' API and conditional Python flags. Research-pin and real-host requirements remain explicit. |
| `scripts/prepare-agent-context-trial.py`, `scripts/tests/test_agent_context_trial.py` | V2 exports root-only treatments and retains required inputs. | The V2 path checks every tree entry including mode, rejects export trees with unreviewed symlinks, initializes fresh repos without a Git template or ambient config and transfers only one parentless commit per repo. Tests cover root-only differences, executable mode, retained optional and required Markdown, opaque IDs, no remotes/alternates and one-commit history. V1 mode still reproduces the historical trees. |
| [PREREGISTRATION_V2.md](PREREGISTRATION_V2.md), [Wii close probe](probes/wii-close.rs), this report | Proposed evidence and decision gates, and reproducible behavior checks. | The Rust probe is a coordinator-only fragment appended in disposable historical test checkouts. It is outside runtime and product tests. |

The acceptance README and schema define logical IDs such as `acceptance/dualsense/buttons` as reserved cases. Manifest history also contains unqualified Rust-shaped IDs. There is no typed Rust runner namespace in the schema. For review, use distinct planned-case and verified-test-reference fields, with Rust target/test and pinned research variants validated by their owning runners. Defer migration and status changes. The existing schema, corpus, manifest data and acceptance status are untouched. No product behavior, public API, protocol, dependency, protected workflow or research pin changed.

## Validation

Coordinator environment: Linux aarch64, Git 2.47.3, Python 3.13.5, Rust/Cargo 1.95.0, Ruff 0.16.9 and Bubblewrap 0.12.0. Local policy was also verified with the hash-locked pre-commit 4.7.0 from the repository's requirements. The host's system `PATH` exposed `python3` without an unqualified `python`. Both managed hooks ran via the isolated interpreter, including its fresh initialization.

| Command or check | Exit and evidence |
| --- | --- |
| `git status --short`, `git fetch origin`, `git branch --show-current`, `git log --oneline -12`, V1-to-head `git diff --stat` | 0 each. Clean initial dedicated checkout, verified current branch and inspected intervening changes. |
| `gh pr view 541` | 1 from the legacy Projects Classic field. JSON/API queries returned 0 and verified the source SHA, base, and open draft state. |
| `gh pr checks 541` | 0, 19/19 passed on the verified source PR head. Ubuntu, macOS and Windows hash-locked install and policy steps passed. The earlier optional pinned-research toolchain failure did not recur. |
| `python3 scripts/check-agent-private-paths.py` and `python3 scripts/check-private-device-data.py` | 0 each. |
| `python3 -m unittest -v test_agent_checks test_agent_context_trial test_private_device_data test_agent_context_inventory test_setup_agent_memory test_acceptance_references` in `scripts/tests` | 0, 16 tests. Earlier source-only focused run passed 9 tests. |
| `ruff check .` and `python3 scripts/check-agent-context-inventory.py --batches` | 0 each. |
| `python3 scripts/check-agent-task.py --api --scripts` | 0 on the research code tip. Each of the five AGENTS completion checks passed (exit 0), as did the API snapshot, Ruff and 285 script tests. An earlier execution filled the temp filesystem during rustdoc and exited 1. Moving the worktree to disk resolved that error. |
| `pre-commit run block-agent-private-paths --all-files` and `pre-commit run block-private-device-data --all-files` | 0 each with the installed tool and with the pinned tool in a fresh hook cache. |
| Pinned `python -m pre_commit run --all-files --show-diff-on-failure` and `python -m pre_commit run --all-files --hook-stage pre-push` | 0 each on an exact research code-tip checkout. Cargo deny and audit passed. The completion runner scans committed history with Gitleaks, while the commit hook scans staged content. File hooks with no applicable files skipped themselves. |
| `python3 scripts/check-protocol-research.py --verify-remote` and `python3 -m unittest -v test_protocol_research` in `scripts/tests` | 0 each, 16 optional regression tests including corpus tests on the adopted pin. |
| `gh run list --branch research/agent-context-audit` | 0, with no dedicated-branch workflow runs observed before report publication. Source PR check results apply to its SHA only. |
| Live hardware, privileged runners, candidate mutation checks, scoring | Unexecuted. Candidate mutation checks had no candidate input. |

## V2 preflight, pilot and telemetry

See the proposed registration for the exact V1 worker prompt, frozen treatment commits, root hashes, input-discovery method, two seven-item rubrics, comparison rule and launch constraints. The private V2 preflight manifest froze randomized IDs/order when it was created before arm preflight. No live worker configuration was frozen because there was no verified worker alias or transport.

| Evidence | Outcome |
| --- | --- |
| Steam held-out matrix, `cargo test --offline --locked -p gr-curated-controllers --lib ablation_heldout_serial_selector1_matrix` | Separate parent/reference targets. Parent compiled and failed with exit 101, observed `Set(Err(Invalid))` for ordinal 11 instead of `Set(Ok(()))`. Tested reference compiled and passed (exit 0). |
| Wii deterministic close discriminator, `cargo test --locked -p gr-curated-controllers --lib heldout_close_replies_to_queued_wii_host_commands_before_destroy` | Separate jailed evaluation copies with empty synthetic sysfs. Same probe and fake close-recording field. Parent compiled with no replies and exited 101. Reference passed (exit 0), with ordered status/write/read replies and one destroy. The reference-only scratch shim enables its stock-driver close path with an injected fake provider. It leaves the close implementation intact. A first probe counted an extra setup status on the reference. Servicing setup before queueing the requests corrected that fixture issue. |
| Root-only A, B, C | Each passed `cargo check --locked --workspace --all-targets --all-features`, `cargo test --locked -p gr-curated-controllers` and `python3 scripts/check-alpha-api.py` (all nine exit 0). Each arm had a separate target and its own API snapshot output directory. Three compiler Markdown inputs and six live-evidence files remained available in every arm. The first jailed build had an unresolved system compiler symlink. Mounting the standard OS alternatives directory read-only resolved it without host configuration changes. |
| Synthetic access probes | Exit 0. In the isolated no-network shell, a synthetic in-checkout sentinel was readable and the outside sentinel, coordinator checkout/manifest and another arm were inaccessible. A probe to a documentation-range IP failed with no usable route. The environment was cleared. Approved dependency cache/toolchain were mounted separately. |
| Worker CLI and trusted transport | `codex --version` and `codex exec --help` both returned 127. No shell-accessible OpenCode CLI alias was found either. CLI aliases, effective worker configuration, and trusted hosted inference while worker tools remain jailed were not verified. No provider checkpoint is claimed. |
| Per-run pilot status | A, B and C all stopped before launch. No candidate patch, runtime duration, token telemetry, prompt/read log, tool transcript, compaction evidence or independent judgment exists. |
| Blinded artifact | Synthetic bundle with only a fixture diff and check status was produced. There is no candidate-derived judge bundle or independent review. |

The Steam baseline's CL-B17 entry names the fix PR, touched source and anticipated short-form test. This is a shared historical disclosure, even though the solution commits and URLs were never supplied to a worker. Any new common delta must be reviewed for solution leakage and re-frozen after renewed discrimination. For Wii, the demonstrated probe covers queued replies and teardown. It does not validate delayed/timeout/failure coverage on arbitrary candidate architectures.

### Record integrity

| Logical artifact | SHA-256 |
| --- | --- |
| Proposed V2 registration | `f6b30802d747e6eac96e5b88e28c5821d4a2ad000a4ee896f90fba3c66752c5e` |
| Private randomized V2 preflight manifest | `f62a153e88a745964dcc6b36183f5a56fc090f318641088f9f5994d2f22f8e6b` |
| Synthetic blind bundle | `23ca613c4d345648d2d27f292a51148634d3db25efaeaee473697e5e382af2b4` |
| Steam discrimination command log | `19a532c52313c02270f5cf791ffedc2dd6486d30415c0438ef7b05a134c96251` |
| Wii baseline behavior log | `2c8c02bb65c47245acc0dc4d0864e7e647f17f8ee868700f66058a79d95cb84b` |
| Wii reference behavior log | `81e83fa1340efa553ee09b683da20a0e61ea7ebc91db6d9af2a20eae2070e244` |
| A offline preflight log | `d0f15d6874365f65c52fe99f6418667be5a4a79a47d722dd83b8d9885cb245b3` |
| B offline preflight log | `42c465e47e52e5a870b98441298f447616449526e06d6612e39c917806c65ebf` |
| C offline preflight log | `a148302a09304fdf8d039db9e18d4c5477a11b69823bc532af029c550da1e583` |
| Synthetic isolation probe log | `f896bf1df833e629ccc5146462af86e2905de62b29618b0faca39933eeb3cbcf` |
| Research code-tip validation log | `562dd503bbfc0aa11655deca3ca072532ab0c61529cc06dbc6a2497c9a949870` |
| Pinned policy validation log | `64a61d9e8ae23504d0770d3b82e05198b175b2824e9207de7d777d20f37cee2d` |
| Frozen V1 report | `741c9ad28d1e1dcd5a1565c64ba67466933b3ae02305f8a797d5b6fc77713f50` |
| Frozen V1 registration as received | `174f7016a1d14d1f239410fc6d14e56da54eb15e14dbb4ed6468ca89fbb48972` |
| Frozen V1 inventory | `2546075e26de15fce22ebe8aa7adfe8f13716ffa17b628bb1e75cb37729a56ad` |

Raw records, trial checkouts, opaque IDs and private paths remain local. Archived V1 snapshots were checked against the source tree.

## Remaining claim audit

The frozen inventory holds 218 files and 2,423,496 Git blob bytes. The V1 report establishes 15 fully reviewed files (155,033 bytes) and two partially reviewed files (222,821 bytes). The inventory's older provisional annotations cannot account for subsequent V1 review, so the generator uses the report-derived assignments as a separate input. The outstanding 201 files comprise 2,045,642 bytes.

| Batch | Files | Bytes |
| --- | ---: | ---: |
| ADRs and architecture | 26 | 100,992 |
| Specifications | 9 | 147,176 |
| Controller documents | 15 | 221,574 |
| Active plans | 37 | 496,474 |
| Validation and policy | 44 | 350,296 |
| Historical material | 70 | 729,130 |

[Exact paths and prior coverage](claim-batches.json) are partitioned by review role. Mixed files are assigned once. Start later with a small validation/policy batch and an ADR/specification batch covering acceptance evidence and lifecycle ownership. Each ledger entry should record frozen revision, path and line range, one primary R (restatement), M (mechanically enforceable), or J (judgment/authority) class, exact enforcement reference, coverage gap and disposition. Split compound claims. Track historical and human-facing evidence in its own ledger. Mechanical equivalence requires direct evidence. A document absent from observed retrieval remains a review candidate.

## Owner decisions before any trial or merge

1. Choose a verified worker harness and demonstrate hosted transport independent of a jailed, no-network tool process. Capture the effective instructions, fresh state and usable telemetry.
2. Decide whether Steam's disclosed fix reference requires a newly registered common tree or a replacement task. Freeze the resulting inputs and repeat the discrimination when necessary.
3. Finish Wii portable held-out test adapters and solution-leakage review. Independently freeze and test the full rubric and judge procedure.
4. Review the mechanical slice and the proposed acceptance reference schema separately. Authorize a scored trial or a merge in a later decision. This audit made no retention, pruning or merge decision.
