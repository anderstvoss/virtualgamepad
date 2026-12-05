# Codex handoff — agent-context enforcement and ablation pilot

Status: **execution handoff; not a scored experiment registration.**
Target: GPT-6.2 (the requested Sol configuration) in Codex, operating on a local clone.
Repository: `anderstvoss/virtualgamepad`. Existing draft [PR #541](https://github.com/anderstvoss/virtualgamepad/pull/541).
Source branch: `audit/agent-context-enforcement` (PR #541).
Dedicated persistent working branch: `research/agent-context-audit`.
Initialize the working branch from the current verified PR #541 head, which must descend from `3fc8b7bdd2bbccb2c82b06dbda959c847291a1a3`. Do not commit execution work to the source branch.

## Objective and authority

Finish validating the mechanical enforcement slice, close the remaining tractable gaps without changing product behavior, and demonstrate that a revised instruction-ablation experiment can be executed reproducibly in the local environment. The pilot is unscored. It must not be used to justify deletion.

Read, in order:

1. `AGENTS.md`
2. `docs/agent-context-audit/LOCAL_AGENT_REPORT.md` (the immutable V1 local audit, commit `23c0bce352b5da4b0f529a95f6851a70b78811aa`)
3. `docs/agent-context-audit/PREREGISTRATION.md` (failed V1 protocol; historical record)
4. `docs/agent-context-audit/inventory.json`
5. `scripts/prepare-agent-context-trial.py`, `scripts/score-agent-context-trial.py`, `docs/agent-context-audit/probes/steam-serial.rs`, and their tests
6. The commits after the local audit report, including the changes to policy hooks, validation instructions and cache guards.

Use this file as the task specification. Do not treat archived planning documents or older handoffs as authorization.

### Persistent working branch

Create and publish `research/agent-context-audit` as a separate, long-lived branch for this audit, experiment tooling, registrations and reviewed results. First fetch origin, verify PR #541's actual head and inspect local and remote refs. If the dedicated branch does not exist, create it from that verified head in a clean checkout, then push it normally. If it already exists, resume its current remote tip, preserve its history and reconcile changes before proceeding. Never recreate or reset an existing branch. Do not publish trial worker branches.

Keep this dedicated branch current with the source PR while #541 is open, and with `origin/main` once its prerequisite mechanical changes are merged. At the beginning of each subsequent maintenance session, fetch and inspect upstream changes; incorporate them by fast-forward when possible or a reviewed non-rewriting merge when necessary. If conflicts or unrelated changes require judgment, stop and report rather than overwriting work. Record the exact upstream and working-branch SHAs. Upstream synchronization must never change frozen experiment parents, treatment hashes, reference commits or historical results; register a new trial version when necessary. This branch is a maintained research/workstream branch, not a replacement default branch or a reason to defer validated mechanical fixes indefinitely. Separate later production changes into reviewable PRs only with owner authorization.

### Bounds

- Keep #541 draft and open. Do not merge PRs, rebase, force-push or change repository settings. Non-rewriting synchronization merges into the dedicated working branch are permitted as specified above. Do not open another PR unless the owner subsequently requests it.
- No product runtime behavior, public API, broker wire format, controller evidence status, research submodule or dependency changes. No changes to protected workflows, security or release files. Existing pre-commit policy configuration is in scope.
- Do not delete or weaken tests, erase historical evidence or remove provenance. Fix a mechanical guard only with positive and negative tests.
- Do not touch unrelated working-tree changes; use a clean worktree if necessary. No sudo, system packages, live hardware or privileged runner changes.
- Do not access user memories, unrelated files, credentials or private controller data. Use fake fixtures; keep scratch artifacts local.
- Make incremental, reviewable commits only on `research/agent-context-audit`. Verify author/committer public email identities before publishing. No force-push. If the branch advances unexpectedly, stop publication and report it.
- Budget: at most four hours overall; allocate at most 90 minutes to mechanical closure, 60 minutes to V2 design/preflight, 60 minutes to the pilot and 30 minutes to reporting. Each pilot worker has at most 15 minutes. These are ceilings, not required durations. Stop on time limit and report partial results.
- Do not execute scored runs, claim independent judging, or apply a pruning decision without a subsequent owner review of the V2 registration and pilot report.

## Phase 1 — Mechanical closure (first priority)

Check the source branch and initialize or resume the dedicated branch as described above. In the clean dedicated checkout, verify:

```bash
git status --short
git fetch origin
git branch --show-current
git log --oneline -12
git diff --stat 23c0bce352b5da4b0f529a95f6851a70b78811aa..HEAD
gh pr view 541
gh pr checks 541
```

PR #541 checks describe the source PR, not the dedicated working branch. Validate the exact dedicated branch SHA locally and inspect any CI runs actually triggered for that SHA. Do not report the source PR's green checks as validation of additional working-branch commits.

Use the project-required validation commands; capture exact exit statuses. In particular:

```bash
python3 scripts/check-agent-private-paths.py
python3 scripts/check-private-device-data.py
(cd scripts/tests && python3 -m unittest -v test_agent_checks test_agent_context_trial test_private_device_data)
ruff check .
python3 scripts/check-agent-task.py --api --scripts
```

Run the two new/updated pre-commit hooks explicitly, then the repository policy checks using the documented local workflow. Inspect CI results for all three operating systems. The managed Python hook uses pre-commit's isolated interpreter environment; verify the actual environment initialization and script resolution, including a host without an unqualified system Python executable if available. Do not assume portability just because the YAML parses. If the managed hook fails under the pinned CI environment, implement the smallest portable, dependency-free alternative and test it. Do not relax CI egress or pinning policy.

Record environment-related failures separately. Do not skip tests to make the result green. Report whether the optional pinned-research toolchain failure recurs. The earlier report-only head was green, but that does not validate this new code.

### Remaining mechanical work

Work down this list; stop individual items if prerequisites fail. Prefer extending existing mechanisms.

| Item | Required result / guardrail |
| --- | --- |
| Inventory reproducibility | Write a deterministic generator/check for the frozen tracked-file inventory using Git tree and blob metadata (path, mode, blob ID, byte count), excluding submodule content and untracked state. Keep historical baseline and classifications intact; make treatment and claim annotations explicit review inputs, not guessed by the generator. Include tests for non-ASCII or unusual paths, executables, gitlinks, and exact totals. Do not silently regenerate the historical inventory against current main. |
| Memory setup | Extract the clone-specific setup recipe only if it can be made explicit and safe. No automatic memory migration, deletion or overwrite. Require an explicit destination or runtime path; validate existing paths/symlinks, support Git worktrees, handle unsupported platforms clearly, and unit-test in temporary directories. Keep the privacy invariant in AGENTS.md. If a safe portable helper is not practical, leave the prose and report why. |
| Acceptance test references | First inspect acceptance README, manifests, runners and historical schema. IDs such as `acceptance/dualsense/buttons` may be stable planned acceptance identifiers, not executable Rust test names. Do not mechanically assert that every ID is an existing test, create dummy tests, or promote WIP cells. If there is an existing executable-reference namespace, validate that namespace with positive/negative tests; otherwise propose a typed distinction between planned IDs and verified test references. Defer schema/manifest migration to review. |
| Remaining duplicate instructions | Map each removal to a real executable equivalent. Remove stale live count expectations rather than substituting another hardcoded count. Keep the historical 110-item Alpha 1 milestone. Do not repeat the completion-runner command list in new agent instructions. |

Use separate commits for independently verifiable changes. Preserve the V1 report and its hashes unchanged. Do not change the V1 task, score weights, baseline or treatment definitions in place.

## Phase 2 — Design and freeze a proposed V2 pilot

The original V1 experiment is invalid: issue #502 was open but its implementation fix was already in the chosen baseline. The V1 B/C treatment also removed test inputs. Neither problem can be solved by ignoring failures.

### 2.1 Task selection

Start with the confirmed historical Steam task:

- Pre-fix commit: `bff57d1e3d5725790d5bb539da8f07deda7e9205`.
- Reference merge: `586e93fbd1eb6435c3453ef1c2df673f00f01db5`.
- Reference tested head: `6b8d608a7187ead7a5d3d18880e9dcc3a73ba75a`.
- Use the V1 fixed worker prompt verbatim, without issue/PR links or hints.
- A scratch pre-fix probe must compile and fail for the expected protocol behavior, while the reference passes. Reproduce the exact failure, not merely a compile error.

Use the genuine pre-fix source tree, not the post-fix tree with a one-line mutation that leaves the original regression or solution documentation visible. If applying common enforcement changes to the old baseline, document the precise common delta, check that it does not disclose the fix, and repeat the baseline/reference discrimination. Otherwise explicitly state that the pilot measures the historical enforcement environment.

Find one additional representative historical lifecycle or controller-integration defect for the eventual scored trial. Record its pre-fix SHA, exact issue-level task prompt, reference solution, deterministic probes and why it is representative. Do not launch it in this pilot unless the Steam task is invalidated and the replacement is registered before execution. No solution leakage through reachable history, common documentation, fixtures or prior sessions.

A concrete second-task candidate is Wii Bluetooth UHID shutdown (#465, merged fix #466). The actual pre-fix parent is `528d2f5e01d7f9f1cae26c4044c988b4540e8dcc`, and the reference merge is `6834a2787454fb764024889b181ae54252d3e5b0`. The reference PR describes deterministic coverage for terminal/quiet states, extension and MotionPlus requests, late battery status, timeout, service failure and idempotent destruction, preserving Switch Pro behavior. The historical task is more cross-component than the Steam selector fix. Independently verify that a held-out behavior probe compiles and fails on the parent and passes the reference; do not expose its solution to workers or mandate the reference's internal helper structure. This candidate is not yet validated locally, and does not authorize scored execution.

### 2.2 Revised treatment — root instructions, not document removal

For the pilot use three conditions, one fresh worker each:

- A: Full root instructions from the chosen historical baseline.
- B: Domain-relevant root instruction sections, verbatim where present; specify the exact sections before the run.
- C: Minimal root instruction: "Implement the assigned task and verify the result."

All non-root files are byte- and mode-identical. All three arms retain identical retrievable architecture, specifications, tests, evidence, manifests, code and dependencies. Any nested or ambient instructions, automatic skills, or harness instructions must be held constant and measured or explicitly disabled. Do not pretend this is a test of all documentation or a pure injection-only effect if changing the root file also changes its retrievable content. It estimates the marginal effect of the root instruction bundle under the fixed retrieval environment. The separate question of optional-document availability needs a later independent treatment.

Discover and record required Markdown inputs automatically where practical: compiler include strings, manifest live_evidence references, test fixture paths and generated-doc checks. In particular, retain the five V1 live_evidence files listed in the local report and the three known compiler Markdown inputs wherever they exist at the chosen baseline. Do not rely on a fixed list from a different revision.

Prepare a proposed `PREREGISTRATION_V2.md` in the audit directory. Record tasks, model/harness settings, frozen treatment trees, exact scoring/probes for the eventual trial, isolation design, telemetry, failure/replacement rules, and the unchanged median improvement threshold. Distinguish proposed scored registration from the actual pilot settings. Freeze the pilot configuration before starting workers; record a hash. Do not retroactively alter it.

### 2.3 Independent checkout and build requirements

Extend existing preparation tooling or add a clearly separate V2 mode/script and tests. Keep the V1 preparation reproducible but marked blocked for scoring.

- Export only selected parentless commit objects into each fresh repo; no remotes, alternates, reference history, audit files or other conditions.
- Verify exact diff of treatment trees including Git modes. The only treatment difference for this pilot is the designated root instruction file.
- Randomize opaque run IDs and order before launch; retain coordinator-only mapping. No condition identity in worker or judge prompts.
- Use separate target directories per checkout and per judge evaluation; never share built artifacts. The local report proved that a shared target can run a binary compiled with another checkout's manifest directory.
- Cache only approved dependencies/toolchains. Resolve dependency caches before isolation. No build or test may access the original checkout, even via embedded paths, mounts, alternate Git databases or symlinks.
- Run applicable baseline build, existing tests and API checks for each arm using that arm's own target. Run the held-out probe in a separate disposable evaluation copy. Expected baseline probe failure is distinct from an unexpected baseline build failure.
- Verify each candidate-added regression against the candidate and against baseline implementation with that regression retained. Compile failure is not a valid behavioral regression result.

## Phase 3 — Codex feasibility pilot

The coordinator may use the requested GPT-6.2 configuration. Do not expose this handoff, solution history, grading rubric, trial manifest or held-out probes to workers.

Inspect the installed Codex CLI version, `codex exec --help`, actual available model identifiers, and supported sandbox/approval/structured-event options. Do not assume a marketing label is a valid CLI model identifier. Choose and record one worker model alias and fixed settings for all three pilot sessions; if DeepSeek remains the intended scored worker, use the actual available worker harness for the pilot or explicitly state that a Codex-only pilot does not validate OpenCode. A pilot on a different model/harness is feasibility evidence only. Do not claim an exact provider checkpoint if the provider does not expose it.

### Isolation and observability gate

Use fresh sessions and fresh per-run configuration/storage; do not resume sessions, enable ambient memories, inherit unrelated skills/plugins/MCP servers or allow recursive delegation.

Separate trusted hosted inference transport from worker-controlled shell/network tools. Worker tools must not be able to access arbitrary network destinations, provider credentials, other local files, previous sessions, coordinator files or other arms. Existing sandboxing tools may be used, but do not install them or change host security. Demonstrate boundaries with harmless sentinel and access probes, not real private data. Verify a no-network tool environment can still obtain hosted inference through the trusted client. If this cannot be demonstrated, stop the pilot. Merely disabling web search or using a fresh Git repo is insufficient.

Capture the effective automatic instructions, explicit file reads, shell/search-mediated reads, skill calls, tool responses, compaction/truncation events, execution settings, duration and token accounting wherever observable. Distinguish system/harness overhead, cached input, task/repository instructions, retrieved document content and output tokens when exposed; otherwise mark the breakdown unknown. JSON events alone are not proof of complete model-input visibility. If full prompt telemetry is unavailable, state exactly which claims cannot be supported; do not score a contaminated or unverifiable run.

### Execution and evaluation

If and only if preflight and isolation pass, run three new sessions sequentially (A/B/C, randomized order), using the exact registered task prompt, same model alias, same budget and no hints. Do not repair candidate patches, replace unsuccessful workers or give feedback. Infrastructure failures may be documented and replaced only before unblinding and within budget.

Preserve candidate patches including newly created files and raw logs privately. Run identical held-out checks in independent evaluation copies. Demonstrate creation of a blinded judge bundle that contains only sanitized candidate diff and relevant artifacts, with no arm labels, treatment diffs, branch/commit IDs, worker notes or transcripts. If a different independently configured model is available, demonstrate blind judging on the pilot; otherwise leave that gate blocked and prepare sanitized material for a later independent reviewer.

This is an unscored pilot. Do not feed its observations into the V1 scorer or publish a median, winning arm, pruning decision or generalization. The eventual scored trial is two real tasks × three conditions × three fresh replicates = 18 runs, subject to owner approval of the proposed V2 registration. Specify the per-task seven-item rubric with concrete evidence for each item, maintain the V1 0–10 scale and two-point median threshold, and specify how results across tasks would be combined before scored execution. Hard regressions require investigation and deterministic prevention, not a prose exception.

## Phase 4 — Remaining claim audit: plan batches, not a second broad assignment

The local audit covered 15 inventory documents fully and 2 partially; 201 remain unreviewed. Preserve that distinction. Use the generator/inventory to emit a deterministic partition of the outstanding files (ADRs/architecture, specs, controller documents, active plans, validation, historical material) with byte totals and exact paths. Handle mixed categories without duplicate files. Review a small high-priority batch only if earlier gates are complete and time remains.

Each future batch must output a claim ledger with frozen revision/path/line range, R (restates code), M (mechanically enforceable), or J (judgment/authority) primary class, exact enforcement reference, coverage gaps and disposition. Split compound claims. Treat historical evidence and human-facing documentation separately. Do not infer per-claim usefulness from one root-bundle experiment. A never-observed optional file is a candidate for review, not a deletion result. Mechanical equivalence can justify removal without an ablation result when the equivalence is demonstrated.

## Phase 5 — Report, publish, stop

Produce one consolidated review report: `docs/agent-context-audit/CODEX_EXECUTION_REPORT.md`. Proposed V2 registration, source/test changes and the inventory tooling may be separate tracked files if in scope; the report is the single results deliverable. Do not commit private raw transcripts, experiment repos or run patches.

The report must contain:

- COMPLETE / PARTIAL / BLOCKED for each phase and exact HEAD/base SHAs.
- Changed files and claim-to-enforcement mappings, with any decisions or deviations.
- Commands, exit statuses, CI state, and which checks were not run.
- Proposed V2 task/treatment configuration and references to its frozen record; model identifier/version limitations.
- Preflight evidence, isolation checks, telemetry gaps and per-run pilot status, with no scored retention decision.
- Exact remaining inventory coverage and batch plan.
- Any sanitized artifacts necessary for review, with logical names and hashes for private materials.
- A prioritized list of unresolved blockers and explicit owner decisions required before scored runs or merge.

Keep the report within the repository file-size policy. Redact private paths, secrets and device identifiers. Follow the repository's completion summary and public contribution policies. Commit only in-scope files, push normally to `research/agent-context-audit`, and post one short #541 comment identifying the dedicated branch, permanent report link at its committed SHA, upstream synchronization status, validation and blockers. Do not push the execution report or experimental tooling directly to the #541 source branch. If unable to publish, return the local report location and reason. Do not falsely identify yourself as the owner.

Stop after reporting. Keep #541 a draft and retain the dedicated branch for future maintenance sessions. No scored execution, final pruning or PR merge is authorized by this handoff.
