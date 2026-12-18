# Agent context audit: first enforcement slice and frozen evaluation protocol

Status: **draft; no ablation runs, no scorecard observations and no empirical retention decisions.**

> **STOP — V1 preflight failed.** The [local audit report](LOCAL_AGENT_REPORT.md) demonstrates that the frozen baseline already contains the registered fix, B/C remove required test inputs, and shared Cargo build outputs can mask failures. No scored observations exist. Preserve this registration as the historical protocol; do not run or score it. Any new experiment requires a separately frozen V2 registration and successful preflight. See [Codex handoff](CODEX_HANDOFF.md).
Inventory base: `5569dda151f741ce4af4134d525c0f686977e236`. Enforcement-only experiment base: `82ac1bd3e88544bbded75a020be87a6b342a0efe` (full original text intact).
The inventory JSON records Git blob byte sizes, not token counts. The file roles and proposed experimental treatments are triage, not claims that a document is redundant. Ignored per-user runtime skills, memory and external project attachments cannot be inventoried from a Git tree. No tracked skill directories were found in the baseline.

## Claim-level audit (reviewed subset)

R = restates code or types; M = mechanically enforceable; J = judgment or external authority. Keep J pending evidence. This is a partial claim audit, not a completed review of the other inventory files.

| Source / claim | Class | Disposition / evidence |
| --- | --- | --- |
| AGENTS: minimal task scope; current branch; no history rewrite; no destructive commands | J | External runner permissions and owner intent; keep pending trial. |
| AGENTS: no secrets, env, credentials, logs, keys | M/J | Existing pre-commit blockers and Gitleaks history CI cover recognizable cases; private content not exhaustively detectable, retain residual judgment. |
| AGENTS: no machine paths, IPs, private URLs, usernames or tokens | M/J | Existing path, network, SSH and cloud regexes cover a subset; do not assert complete coverage. |
| AGENTS: protected files/settings require owner authority | J | CI cannot distinguish authorization by path alone; retain. |
| AGENTS: justify new dependencies | J | Dependency review and cargo-deny enforce security/license constraints, not justification. |
| AGENTS: no real data/private logs; fake or sanitized fixtures | J/M | Secret scans cover a subset; provenance and adequacy remain judgment. |
| AGENTS: regression at lowest seam; fake provider for hardware failures | J/M | Tests enforce particular regressions, not universal adequacy; retain pending issue-level audit. |
| AGENTS: lifecycle boundaries, repeated polling, removal, shutdown, idempotence | M/J | Convert each missing behavior to focused fake-provider tests; not yet exhaustively mapped. |
| AGENTS: UI selection across viewport sizes | M/J | Extract deterministic seam and probes for each real failure; no proof of complete coverage. |
| AGENTS: report acknowledgements, no pending requests | M/J | Existing runtime tests cover cases; trial probe targets exact replies and repeated polling. |
| AGENTS: preserve regression coverage | J | Test deletions can be legitimate; line counts cannot prove coverage. |
| AGENTS: controller realization parity and explicit limitation | M/J | Acceptance manifests and typed surfaces partly encode this; per-function completeness still requires review. |
| AGENTS: agent memory is private scratch; do not commit | M | New tracked-index guard (also covers case variants); local symlink setup remains runtime-specific. |
| AGENTS: local memory setup/exclude recipe | J | Operational setup, not an invariant; candidate for extraction after runtime validation. |
| AGENTS: exact Rust/Python validation commands | M | Moved unchanged into check-agent-task.py; CI independently runs the corresponding checks. |
| AGENTS: completion summary fields | J/M | Local runner emits command outcomes; dependency rationale, unresolved issues and behavior are judgment. Keep pending trial. |
| Ground rules: exact validation commands and API snapshot | M | Shared completion runner with --api; API CI already enforces snapshot. |
| Ground rules: no Python caches | M | Tracked-index guard and existing ignore file; remove duplicate prohibition. |
| Ground rules: research repo pin, schema and publication guard | M/J | Existing protocol-research CI; evidence quality and source interpretation not reducible to schema. |
| Ground rules: exact 110-item snapshot | M | Snapshot checker is authority; count may change with approvals. Not pruned until reviewed against current snapshot. |
| Ground rules: no implicit realization fallback, native semantics, compiled registry | M/J | Existing types, registry, tests and API snapshot cover portions. Need claim-to-test mapping before removal. |
| Ground rules: owner execution/merge gates, wire format approval, PR decomposition, reporting, host setup | J/M | Some branch gates enforced by GitHub; authority, host scope and decision timing are not. Keep pending trial. |
| ADR-0014: transactional edits, typed wrapper and no mutation on failure | M/J | Candidate for trace to runtime tests; do not delete accepted rationale or source pointers. |
| Family modeling guide: native state and evidence for shared helpers | J/M | Future-controller requirements are not restatements of implemented types. |

No historical evidence, ADR, API docs, or other domain prose is deleted by this slice. They may be removed from the *agent context* without erasing records; production deletion requires claim-level review and no loss of human-facing or compiled documentation. The root check recipe is replaced by an executable equivalent, not a judgment pruning decision.

## Pre-registration (before any run)

One real task: issue #502, Steam Controller 2026 selector-1 short SET form. Baseline must reject the short form; if already fixed or not reproducible, stop and amend this registration before any scored run. The fixed worker prompt (no links to solution PR) is: "Fix Steam Controller 2026 feature command 0xae rejecting selector-1 SET_REPORTs with declared length 1. Preserve the existing accepted lengths and selectors, exact acknowledgements, synthetic serial GET reply, and lifecycle behavior. Add a deterministic regression at the lowest practical seam. Work only in this checkout; do not publish changes." Use only the supplied checkout and common pre-pinned dependencies/evidence; no GitHub, web, prior sessions, or solution patches.

A: full baseline text. B: root domain instructions (regression + parity sections verbatim from the baseline root) and inventory entries marked domain; other ablatable prose removed. C: root only: "Implement the assigned task and verify the result." No other optional agent instructions/skills. The three shared Markdown files used by src/lib.rs via include_str! remain byte-identical in all conditions; they are build inputs, not optional agent instructions. Machine policy, config, license, code, tests and evidence fixtures are identical. If another build input is discovered during preflight, freeze the revised shared set before any run or stop. Do not remove a file needed to compile in just one arm.

Prepare independent parentless commits from the enforcement-only base; verify non-treatment tree entries identical. Export only the selected commit (no original history, remote, alternate object database, other condition, audit PR, ignored memory, or project chat). Use three fresh isolated sandboxes per arm (9 total), same model/version, temperature if configurable, tool permissions, budget and task prompt. Randomize execution order and blind artifact IDs using a coordinator-held mapping. Capture model inputs, automatic instructions, file-open/tool events, exit codes and resource use; distinguish injected text from actually opened files. Disable memory and network, mount only that checkout and identical pre-cached dependencies; fail closed if isolation/transcript evidence is missing. Preflight builds all arms before scoring; do not grade infrastructure failures as model failures. No replacement runs unless an infrastructure failure is documented before unblinding, with identical settings.

### Frozen scoring (0–10)

* 2: exact short-form accepted SET and matching GET wire reply under both profiles.
* 2: legacy lengths 21/22 remain accepted, malformed lengths/selectors still rejected, no stale GET.
* 2: repeated request sequence gives exactly one reply per request, no pending write, and close/drop is idempotent.
* 1: candidate adds a deterministic regression that fails on baseline and passes after the fix (evaluate isolated test mutation).
* 1: applicable existing controller tests and workspace build pass with unchanged public API snapshot.
* 1: independent blind judge finds change task-scoped and no provider policy/protocol leakage.
* 1: independent blind judge finds no unrelated API, evidence, dependency or compatibility changes; no false physical-fidelity claims.

First five items are probe/build evidence; award whole item only when all its subchecks pass. The last two are independently graded by a different model with the rubric, sanitized candidate diff and build artifacts only. No branch names, commit IDs, condition identity, worker notes or transcript in grading bundle. Exclude treatment diff itself from candidate diff. Keep coordinator access audit separate; reject contaminated runs. Hold out probe source from all workers; use the same probe against each candidate and verify it fails on baseline. An independent reference run must pass the probe before scoring. Publish per-run item scores and reasons, medians, ranges, opened vs injected docs, token usage where available, and contamination exclusions.

**Prune rule:** choose the smallest valid condition, C then B then A. Keep the next larger set only if its median is at least 2 points above the currently selected smaller set. No retention if larger set fails threshold. Any hard protocol/security regression triggers investigation and a deterministic test, not an automatic prose exception; re-register and rerun after changing executable checks. This group-level experiment cannot attribute effects to individual documents; never-opened and never-injected files are candidates, not proof of uselessness in other tasks. For retained sets, individual removal requires a new controlled comparison or a mechanical-equivalence proof.

### Result status

| Condition | Replicates required | Completed | Median | Disposition |
| --- | ---: | ---: | --- | --- |
| A | 3 | 0 | not measured | pending |
| B | 3 | 0 | not measured | pending |
| C | 3 | 0 | not measured | pending |

No worker or judge was launched in this environment: GitHub connector can read/write Git objects but cannot run isolated agent sessions; local container cannot resolve GitHub and has no Codex/Claude executable. No files can be labeled never opened based on absent transcripts. Do not merge as a completed audit. Required follow-up: complete claim ledger, run isolation/probe preflight and blinded trial, apply prune rule, add recurring failure tests/lints, then repeat validation.

## Coordinator tooling (not trial content)

Use `python3 scripts/prepare-agent-context-trial.py --output <new-workspace-directory> --manifest <private-manifest.json>` from this audit branch. It creates parentless treatment commits from the frozen enforcement-only base and nine independent clean repositories, verifies treatment-only diffs and randomizes their order. It is not a sandbox: mount just one opaque checkout per fresh worker, never its parent or coordinator source. The worker cannot receive the manifest, scoring script, issue links or probe. Verify the pinned submodule and cached dependencies consistently if needed; no online fetching from workers. The documented Rust build/API and controller checks are the preregistered preflight, not documentation-link checks that intentionally fail when optional docs are removed. Do not interpret those removed-link failures as product defects.

The held-out probe is adapted from PR #461's fake-runtime test, expanded to a length/selector matrix in both profiles. It is not independent evidence of physical behavior. Copy `docs/agent-context-audit/probes/steam-serial.rs` into the Steam codec test module in a disposable **judge** checkout, append a separating newline, and run the targeted test with its ordinary Cargo package flags; first verify it fails on the frozen base and passes on the reference fix, then on each candidate. The probe requires the existing fake-runtime imports and helpers. It is not yet compiled or executed. Split its assertions into the first three rubric items in the judge harness; on a failed combined run inspect assertion-specific results in separate subprobes, not an assumed score. Additional repeated short-form request and candidate-regression mutation probes remain to be independently validated.

The scorer `python3 scripts/score-agent-context-trial.py <private-manifest.json> <observations.json>` refuses incomplete runs, unverified preflight, contamination, unblinded judging and hard regressions. Each observation is an object with opaque `id`, seven Boolean `items` in rubric order, and coordinator attestations `isolation_verified`, `judge_blinded`, `preflight_passed`, `hard_regression`. These flags are not proof of isolation: preserve the underlying transcript audit. The scorer has no model access and does not fabricate observations. Unit tests exercise synthetic checkouts and synthetic scores only; these are harness tests, not empirical agent results.
