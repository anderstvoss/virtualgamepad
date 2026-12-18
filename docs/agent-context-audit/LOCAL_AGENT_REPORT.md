# Local agent-context audit — PR #541

**Report status:** final for this audit slice. **Experiment status: BLOCKED.**
**Audit agent:** local DeepSeek V4.1 Flash worker via OpenCode CLI 2.4.3, not a GitHub-hosted runner.
**Scope:** bounded agent-context inventory/claim audit, validation of the enforcement slice in PR #541, and a feasibility check of the preregistered A/B/C ablation. This report is the only artifact committed by this audit. No production, CI, documentation, test, manifest, or configuration change is proposed as already applied. No refactoring was implemented.

**Bottom line.** The enforcement slice is narrow but functional: the tracked-index guard, the completion runner, and the replacement check recipes work, and all 13 required CI checks pass; one non-required check fails for an unrelated toolchain reason. The preregistered A/B/C experiment cannot produce a valid score. Two independent stop conditions apply:

1. The frozen "enforcement-only" baseline `82ac1bd3` already contains fix `586e93fb` for the registered task (issue #502). The held-out probe passes on the baseline; the registered premise "baseline must reject the short form" is false.
2. The B and C treatments remove five `ablate`-classified Markdown files that a workspace test (`acceptance_manifests.rs`) reads as `live_evidence`. B/C preflight fails, so the arms are not comparable under the frozen rules.

No worker or judge session was started. There are zero scored observations and no retention decision. The preregistration's stop conditions, not the audit agent, decide this status.

---

## A. Scope, authority, and result

### A.1 What was asked

- Build a bounded inventory and claim audit of agent-facing context in the repository.
- Validate the enforcement changes in draft PR #541.
- Check whether the preregistered A/B/C ablation is feasible, without running it if its own gate conditions fail.
- Report defects; do not correct the methodology or implement the proposed refactoring.
- Commit only `docs/agent-context-audit/LOCAL_AGENT_REPORT.md` and post one short PR comment.

### A.2 What was done

- Verified the repository identity, the three frozen revisions, and the PR state.
- Read the nine PR-supplied audit/tooling files completely.
- Verified the inventory against the Git tree at `5569dda1`: paths, blobs, byte sizes, coverage, and modes.
- Read the priority agent-facing documents and built a bounded claim ledger (Section C).
- Inspected the enforcement diff, ran its focused tests and guard, and queried CI.
- Validated the held-out probe on the pre-fix commit, the frozen baseline, the reference fix, and a scratch revert.
- Prepared and inspected the nine parentless A/B/C checkouts; ran preflight tests on each arm.
- Audited the local OpenCode/model/isolation options against the preregistered requirements.

### A.3 What was not done

- No worker session, judge session, scored observation, or retention decision.
- No live hardware, sudo, system package installation, or network-dependent repository write.
- No full `cargo fmt`/`check`/`clippy`/workspace test on the audit branch; the audit branch changes no Rust code. Targeted tests are listed in Section J.
- No line-by-line claim audit of 201 of the 218 inventory files. Coverage is stated explicitly and is not a claim that unreviewed material is redundant.

### A.4 Result table

| Item | Result |
| --- | --- |
| Enforcement slice functional | Yes, with the defects in Section H |
| CI checks | All 13 required contexts pass; 18 of 19 reported checks pass, with one non-required toolchain failure (`Pinned protocol research`) |
| Inventory integrity (path/blob/bytes) | Exact; modes omitted |
| Held-out probe discriminates | Yes: fails pre-fix, passes baseline/reference, fails scratch revert |
| Registered baseline rejects short form | **No** — it already accepts it |
| A/B/C preflight | A passes; B and C fail on `acceptance_manifests` |
| Valid scored runs | **0 of 9** |
| Prune-rule decision | Not reached |
| Report committed | This file only |

---

## B. Frozen inputs and repository state

### B.1 Revisions

| Role | Revision | Verified relationship |
| --- | --- | --- |
| Inventory baseline | `5569dda151f741ce4af4134d525c0f686977e236` | `refs/heads/main` at audit time; contains fix #461 |
| Enforcement-only base | `82ac1bd3e88544bbded75a020be87a6b342a0efe` | Parent is `5569dda1`; enforcement commit only |
| Audit/PR head | `279212b730faf66e42546986181c124e41b22784` | Descendant of `82ac1bd3`; PR #541 head |
| Pre-fix parent | `bff57d1e3d5725790d5bb539da8f07deda7e9205` | Parent of the #461 fix merge |
| #461 fix merge | `586e93fbd1eb6435c3453ef1c2df673f00f01db5` | Reachable from `82ac1bd3` and `5569dda1` |
| #461 tested head | `6b8d608a7187ead7a5d3d18880e9dcc3a73ba75a` | Passes the held-out probe |

`git merge-base --is-ancestor` confirms `5569dda1` → `82ac1bd3` → `279212b7`, and `586e93fb` is an ancestor of `82ac1bd3`. The enforcement-only base is therefore **post-fix**, not a pre-fix baseline.

### B.2 PR and CI state

- PR #541 is open, draft, head `279212b7`, base `main`, mergeable.
- The repository is **public** (`visibility: PUBLIC`, `isPrivate: false`). The CI `policy` job has `if: ${{ !github.event.repository.private }}`, so it runs.
- Branch protection for `main` lists 13 required contexts, matching the "13 required checks" statement in `docs/plans/pre-controller-buildout/ground-rules.md:30`.
- `gh pr checks 541`: 19 checks reported, 18 pass, 1 fail. All 13 required contexts pass. The one failure is the non-required `Pinned protocol research` check; its log shows a `rustup` component conflict (`clippy-preview` / `bin/cargo-clippy`) while `test_alpha_api_snapshot.py` renders a rustdoc fixture. It is a toolchain/infrastructure failure, not a failure of the PR's audit scripts. `Policy checks` pass on Ubuntu, macOS, and Windows.

### B.3 Environment used for local validation

| Component | Version / result |
| --- | --- |
| OS/kernel | Linux 6.12 aarch64 |
| Git | 2.47.3 |
| Python | 3.13.5 |
| Cargo | 1.95.0 |
| OpenCode CLI | 2.4.3 (`opencode-cli`, no `opencode` on `PATH`) |
| Bubblewrap | 0.12.0 (sentinel isolation test passed) |
| Podman | 5.4.2 (not used for scored runs) |

---

## C. Claim ledger

### C.1 Method and vocabulary

Classes follow the preregistration: **R** = restates code or types; **M** = mechanically enforceable; **J** = judgment or external authority. A claim can carry two classes. Dispositions are deliberately limited to this set:

| Disposition | Meaning in this report |
| --- | --- |
| `retain` | Keep in agent context; no current replacement. |
| `retain-pending` | Keep until the blocked trial or issue-level review resolves it. |
| `rewrite` | Text is stale, ambiguous, or contradicts the current executable check; correct the wording. |
| `extract` | Replace duplicated prose with a pointer to an executable check; do not delete the rule's intent. |
| `move` | Belongs in human/history material, not agent context; no deletion proposed here. |
| `blocked` | Cannot decide until the experiment premise or preflight is fixed. |

`covered` is not used as a disposition. A mechanism is cited only where it checks the stated claim directly. A nearby test, a manifest field, or a CI job is not treated as proof of universal compliance. "Partial" in the evidence column means the mechanism covers a recognizable subset only.

### C.2 Coverage

- Nine PR files read completely: `PREREGISTRATION.md`, `inventory.json`, `prepare-agent-context-trial.py`, `score-agent-context-trial.py`, `check-agent-private-paths.py`, `check-agent-task.py`, `test_agent_checks.py`, `test_agent_context_trial.py`, `probes/steam-serial.rs`.
- Seventeen inventory documents received line-item review (fifteen complete, two partial): `AGENTS.md`; `ground-rules.md`; `CORE_ARCHITECTURE.md`; `CONTROLLER_SUPPORT.md`; `CONTROLLER_PACKAGE_ARCHITECTURE.md`; `CONTROLLER_FAMILY_MODELING.md`; `PHYSICAL_VALIDATION_POLICY.md`; `DEVICE_DATA.md`; `STEAM_CONTROLLER_2026.md`; `APPLICATION_API.md`; `README.md`; `CONTRIBUTING.md`; `docs/README.md`; `acceptance/README.md`; `docs/history/alpha-1/AGENT_START_HERE.md`; `IMPLEMENTATION_PLAN.md` (agent workflow and validation sections, not every historical step); `docs/api/API_INVENTORY.md` (generation path and structure, not a 190 KB line audit).
- **201 of 218 inventory files were not claim-audited.** By treatment: 128 `ablate`, 48 `domain`, 25 `shared`. The private list is hashed in Section J. This is a bounded audit, not a repository-wide proof.

Source aliases: `AGENTS` = `AGENTS.md`; `GR` = `docs/plans/pre-controller-buildout/ground-rules.md`; `IMPL` = `docs/plans/pre-controller-buildout/IMPLEMENTATION_PLAN.md`; `CORE` = `docs/CORE_ARCHITECTURE.md`; `SUPPORT` = `docs/CONTROLLER_SUPPORT.md`; `PKG` = `docs/spec/implementation/CONTROLLER_PACKAGE_ARCHITECTURE.md`; `FAM` = `docs/spec/implementation/CONTROLLER_FAMILY_MODELING.md`; `PHYS` = `docs/PHYSICAL_VALIDATION_POLICY.md`; `STEAM` = `docs/STEAM_CONTROLLER_2026.md`; `DEV` = `docs/DEVICE_DATA.md`; `API` = `docs/APPLICATION_API.md`.

### C.3 Ledger

| ID | Source:lines | Claim (abridged) | Class | Mechanism / evidence | Disposition |
| --- | --- | --- | --- | --- | --- |
| A1 | AGENTS:5 | Keep changes minimal and task-scoped | J | No local mechanism; review and diff scope | retain-pending |
| A2 | AGENTS:6 | Work only on the current branch | J | Session/runner context; not a repository invariant | retain-pending |
| A3 | AGENTS:7 | No secrets, credentials, `.env`, logs, keys | M/J | Gitleaks hook + history CI; env/key/log/binary blocker hooks; recognizable cases only | retain |
| A4 | AGENTS:8 | No local paths, usernames, private URLs/IPs, tokens | M/J | `block-local-paths`, `block-ssh-hosts`, `block-cloud-uris`, `block-local-network-targets`; subset only | retain |
| A5 | AGENTS:9 | Protected files/settings need explicit instruction | J | CI cannot distinguish authorization by path alone | retain |
| A6 | AGENTS:10 | Do not rewrite history | J | No repository check; branch protection does not prove intent | retain |
| A7 | AGENTS:11 | Do not run destructive commands | J | No local mechanism | retain |
| A8 | AGENTS:12 | Justify new dependencies | J | `cargo-deny`/review enforce policy, not rationale | retain-pending |
| A9 | AGENTS:13-14 | No real user data/private logs; fake or sanitized fixtures | J/M | Secret scans and a private-device-data guard exist; provenance/adequacy remain judgment; guard is not wired (Section H) | retain |
| A10 | AGENTS:18-20 | Every fixed bug gets a lowest-seam regression; hardware symptoms need a fake-provider test | J/M | Per-bug tests exist; no universal check; issue-level mapping not done | retain-pending |
| A11 | AGENTS:21-23 | Test creation, host probe/reverse events, repeated polling, removal, shutdown, idempotent cleanup | M/J | Targeted lifecycle tests exist per family; not exhaustively mapped to every stated boundary | retain-pending |
| A12 | AGENTS:24-26 | UI selection helpers tested beyond viewport; no manual-only verification | M/J | No repository-wide check; depends on extracting deterministic helpers | retain-pending |
| A13 | AGENTS:27-29 | Every declared report type and exact ack; no request pending across polling | M/J | Runtime/codec tests cover many reports; the held-out probe covers only the `0xae` matrix | retain-pending |
| A14 | AGENTS:30-31 | Preserve prior regressions; add focused tests | J | Test deletions can be legitimate; line counts cannot prove coverage | retain |
| A15 | AGENTS:35-40 | Realization parity; explicit provider limitation with reason and regression test | M/J | `acceptance_manifests.rs:26-80` enforces declared cells, the status vocabulary, `test_id`, and a reason for `wip`/`not-supported`/`virtual-live`; it does **not** prove per-control parity or that `test_id` exists | retain-pending |
| A16 | AGENTS:44-47 | Agent memory is private scratch; never commit; only `.agents/.gitkeep` tracked | M | `check-agent-private-paths.py:7-22` blocks `.agents/memory` (casefold), `__pycache__`, `.pyc` in the index; hook `.pre-commit-config.yaml:37-42`; tests `test_agent_checks.py:23-41` | retain |
| A17 | AGENTS:49-72 | Local memory symlink/exclude recipe | J | Runtime-specific setup; not an invariant | retain-pending |
| A18 | AGENTS:74-77 | Run `python3 scripts/check-agent-task.py` (add `--scripts` for Python changes) | M | `check-agent-task.py:11-32` mirrors the AGENTS commands; `--scripts` adds Ruff and script tests; tests `test_agent_checks.py:43-66` | retain |
| A19 | AGENTS:79-120 | Completion summary fields and exact format | J/M | Runner emits command outcomes; behavior, dependency rationale, and unresolved issues remain judgment | retain-pending |
| G1 | GR:7 | Branch from current `main`; designated branch or `post-alpha/<brief>` | J | Process convention; external branch state | retain |
| G2 | GR:8 | Research repo pin, schema, publication guard, no raw captures | M/J | CI validates submodule and research tools (`ci.yml:508-545`); evidence quality remains J | retain |
| G3 | GR:9 | virtualgamepad pins `protocol-research/` | M | `.gitmodules` + CI submodule checkout; `check-protocol-research.py` | retain |
| G4 | GR:13 | Starting execution is the owner's call; respect "Blocked by" | J | External issue/owner state | retain |
| G5 | GR:14 | Keep compiled, curated architecture; no runtime profiles/plugins/fallback | M/J | Types, registry, and tests support the shape; no single check for every listed prohibition | retain |
| G6 | GR:15 | Checker must print "matches the reviewed snapshot (110 items)" | M | Checker prints `len(views["all"]["items"])`; snapshot has **226** items (`check-alpha-api.py:124`, `ALPHA_API_SNAPSHOT.json`). The literal is stale. | **rewrite** |
| G7 | GR:16 | Protected files need an explicit owner comment | J | CI cannot verify authorization | retain |
| G8 | GR:17 | Do not change broker wire format/version without asking | J | No local check | retain |
| G9 | GR:18 | One brief step = one PR; regression at lowest seam; never weaken tests | J/M | Review/CI; no mechanical proof of non-weakening | retain-pending |
| G10 | GR:19 | Bluetooth-bus UHID available now; real radio deferred to #164; `wip/btvirt` not evidence | M/J | `linux.uhid.bluetooth` is a declared realization; `registry.rs:466`; physical radio remains deferred | retain |
| G11 | GR:20 | No hosted uinput/UHID runner; privileged CI stays off | M | No privileged job exists in `ci.yml`; job list is rust-lint, cross-target-lint, msrv, rust-test, policy, supply-chain, dependency-review, python-scripts, protocol-research | retain |
| G12 | GR:24 | Run `check-agent-task.py --api`; add `--scripts` when scripts change | M | `check-agent-task.py:20-31`; `check-alpha-api.py` via `sys.executable` | retain |
| G13 | GR:26 | Host packages and known bare-host Python failures; report, do not skip | J | Environment-specific; runner reports `not run` on `OSError` | retain |
| G14 | GR:30 | All 13 required checks green; branch current | M | GitHub branch protection currently lists 13 contexts; external state, not a repo file | retain |
| G15 | GR:31 | Windows revocation download failure: re-run once; never disable revocation | M/J | CI has a bounded fetch retry; policy is judgment | retain |
| G16 | GR:32 | Merge modes/gate/owner-merge list in `IMPLEMENTATION_PLAN.md` §1.6 | J/M | Plan §1.6 exists; merge authority is external | retain |
| G17 | GR:36-40 | Reporting labels, tracking issue, GraphQL workaround, stop conditions | J | External process | retain |
| G18 | GR:44-47 | Background project files and fallback to #176 | J | Some project files live outside this repository | retain |
| I1 | IMPL:171-181 | Exact validation command block | M | Mirrors `check-agent-task.py`; `ruff` and script unittest selection match | retain |
| I2 | IMPL:176 | API check prints "(110 items)" | M | Same stale literal as G6; current count 226 | **rewrite** |
| I3 | IMPL:169-185 | Known environment failures listed, not skipped | J | Accurate as guidance; not machine-checked | retain |
| C1 | CORE:3 | Standalone compiled library; no routing/profiles/discovery/automatic fallback; identity options are not descriptor injection | J/M | Typed creation paths and registry; no runtime profile API; no single check for all negatives | retain |
| C2 | CORE:11-17 | Five exact primary realization IDs and their meanings | R | `RealizationId`/registry; manifests; `CORE_ARCHITECTURE.md` table matches code | retain |
| C3 | CORE:19 | `RealizationTargetSet::new(&[...])` static membership; mismatch fails, no fallback | M | `gr-realization-api/src/lib.rs:86-115`; codec tests | retain |
| C4 | CORE:23-28 | One compile-time family list; `FAMILIES` registry with manifest/topology/surfaces | R/M | `registry.rs:260`; `acceptance_manifests.rs:82-116` requires one TOML per family and exact target cells | retain |
| C5 | CORE:30-34 | Target-scoped subsystems, resources, refused operations, creation toggles | R | Registry metadata; not exhaustively tested by the audit | retain |
| C6 | CORE:36-43 | All seven ordinary-root constructors use `create_<family>(CreationOptions, Options)` | R | Code inspection; API snapshot | retain |
| C7 | CORE:45-50 | Broker allowlist; no descriptor injection or arbitrary worker executables | M/J | `BrokerError::UnsupportedController`; broker tests; boundary is partly review | retain |
| C8 | CORE:52-55 | No ordinary-root API/wire/descriptor change; UHID Bluetooth bus metadata | M | API snapshot check; codec/manifest tests | retain |
| C9 | CORE:67-71 | Personalities own feature values, sequences, timing; UHID has no family branches | R/M | Code + protocol tests; not a formal proof of "no branches" | retain |
| C10 | CORE:77-81 | Candidate clone/validate; bounded queue; at most one host event per service; reserved reply slot | M | `gr-hid/src/lib.rs` `update` validates candidate; session tests | retain |
| C11 | CORE:83 | `service` is the root API; `poll_output` is excluded; call on readiness/deadline | R/M | `service`/`poll_output` alias in family handles; API snapshot | retain |
| C12 | CORE:85 | `close()` terminal; STOP vs consumer CLOSE/OPEN distinct | M | Lifecycle tests; not every family checked by this audit | retain |
| C13 | CORE:89 | Unsupported mappings need a technical reason and regression coverage | J/M | `UnavailableInRealization`/`UnsupportedControl`; manifest `reason` required for non-evidence statuses; `test_id` is not verified to exist | retain-pending |
| C14 | CORE:91 | Compound helpers preflight, reverse rollback, per-component identity, cleanup | M | Compound tests exist; audit did not run the full suite | retain |
| C15 | CORE:93 | Audio is opt-in; requested audio is a required component; no PCM from HID alone | M/J | Code + audio tests; physical matching remains J | retain |
| C16 | CORE:97 | Research submodule pinned, `update = none`, no network for ordinary builds | M | `.gitmodules`; CI; `check-protocol-research.py` | retain |
| C17 | CORE:99 | Private fake-I/O seams; kernel/physical/SDL/Steam/audio/BT are separate axes | J | Evidence policy; no single check | retain |
| S1 | SUPPORT:8-10 | Family-level status remains WIP; per-function manifest cells can be finer | R/M | `SUPPORT` matrix + `acceptance/*.toml`; `STATUS.md:17` consistent | retain |
| S2 | SUPPORT:16-19 | Realization levels; dummy_hcd is refused by normal constructors | M | `CORE:16`; acceptance tests; code inspection | retain |
| S3 | SUPPORT:29 | Real radio is reserved; no declared realization | R | Registry target list | retain |
| S4 | SUPPORT:33-45 | Per-controller matrix cells and exact target inventory | M | Compared all seven `acceptance/virtualgamepad.*.toml` realization lists to the table; no mismatch found | retain |
| S5 | SUPPORT:47-59 | Bluetooth-bus UHID is local HID, no radio/pairing; actual BT deferred | M/J | Code + docs; physical claims remain deferred | retain |
| S6 | SUPPORT:61-64 | dummy_hcd creation is rejected before host construction | M | Code + acceptance tests | retain |
| S7 | SUPPORT:68-72 | Native `<Family>Inputs`, `inputs()`, `<Family>Status`, transactional setters, `neutralize()` | R | Code + API snapshot | retain |
| S8 | SUPPORT:76-92 | Explicit status vocabulary and promotion rules | R/M | `acceptance_manifests.rs:54-77` restricts status strings and requires fields | retain |
| S9 | SUPPORT:94-97 | No family-level target promoted; some functions are `virtual-live`/`physical-evidence` | J | Evidence ledger; not a code invariant | retain |
| S10 | SUPPORT:101-107 | The seven TOMLs are the per-function matrices; do not promote a family from one cell | M | `acceptance_manifests.rs`; human review | retain |
| S11 | SUPPORT:109-111 | Normal root constructors reject dummy_hcd | M | Code + tests | retain |
| P1 | PKG:8-15 | Each module owns private state, native types, manifest, personality, encoders, typed surfaces; no profile IDs/YAML/stringly controls/shared mutable state | J/M | Code shape; no lint proves every negative | retain |
| P2 | PKG:19-23 | Range-validated newtypes with exact domains; no core numeric normalization | R | Code inspection; not exhaustively tested | retain |
| P3 | PKG:25-29 | Only face-button/D-pad convenience; candidate-edit or same-path typed setters; rejection discards candidate | M | `gr-hid` `update` clones/validates candidate; tests | retain |
| P4 | PKG:33-37 | Every realization has a typed immutable surface; metadata is presentation-only | R/M | Code + API snapshot; not a formal proof | retain |
| P5 | PKG:39-42 | `UnavailableInRealization` vs `UnsupportedControl`; no silent generic mapping | R | `gr-controller-contract/src/lib.rs:808-825`; family tests | retain |
| P6 | PKG:46-51 | Evidence before advertising; neutral/bounds/atomicity/encoding/reverse/retry/closure tests | J/M | Family test suites exist; no universal checklist enforcement | retain-pending |
| P7 | PKG:53-54 | Adding a controller changes only its package, root re-exports, tests, docs | J | Review invariant | retain |
| P8 | PKG:58-60 | UHID implements `gr-hid::Protocol`; validation precedes ack; retained unsent bytes | M | `gr-hid` runtime + tests | retain |
| P9 | PKG:62 | Compiled manifests declare `RealizationId` and `RealizationTargetSet` membership | R | Code + `acceptance_manifests.rs` | retain |
| P10 | PKG:66-75 | Ephemeral UHID identity suffix; reject oversized/NUL; entropy for Sony; tests inject identity | M | `gr-provider-linux-uhid/src/lib.rs:479-489`; tests | retain |
| P11 | PKG:79-85 | Evdev feedback serviced internally; 64 stored effects; typed observations; terminal errors | M | `common/feedback.rs`; session tests | retain |
| P12 | PKG:89-93 | `service(callback)`; `poll_output` alias; terminal sessions expose no readiness/deadline | R/M | `dualsense.rs:2016-2031`; lifecycle tests | retain |
| P13 | PKG:95-100 | Required work before optional observers; cap 32; `dropped_output_events`; no async runtime | R/M | `common/session.rs:566,657` (cap 32); `dropped_output_events` accessors; code | retain |
| P14 | PKG:104-111 | Sony identity ownership; default unchanged; other targets reject before opening resources | M | Identity/creation tests | retain |
| P15 | PKG:115-119 | Exact `NativeHidRealization.target`; provider rejects mismatch without fallback | M | Code + codec tests | retain |
| P16 | PKG:121-125 | `Runtime::update_protocol` for caller-driven topology; no plugin interface | R/M | Code; review | retain |
| P17 | PKG:127-131 | Persistent-resource pattern; external exporter may retry after failure; atomic replacement | J/M | Accepted pattern; tests exist but not audited fully | retain |
| P18 | PKG:133-137 | Native controls stay typed; document restrictions; Wii production deferred | J | Policy/authorization | retain |
| T1 | STEAM:76 | Synthetic or caller-selected serial; uinput has no HID feature/unique-ID setter | R/M | Code + tests | retain |
| T2 | STEAM:190-201 | Feature 1 attributes, settings behavior, unverified individual requirements | J/M | Codec tests; evidence gaps remain explicit | retain |
| T3 | STEAM:203-254 | Judgement calls and "No evidence" items | J | Evidence policy; keep pending physical work | retain |
| T4 | STEAM:258-263 | Deterministic Steam checks cover fixtures, requests, replies, limits, lifecycle | M | `cargo test ... steam_controller_2026`; targeted probe | retain |
| T5 | STEAM:282-297 | `0xae` selector-1 accepts declared lengths 1/21/22 in 64-byte numbered SET buffers; others rejected; serial GET unchanged | R/M | `codec.rs` match; existing regression test; held-out probe | retain |
| T6 | STEAM:6 | `TODO(alpha2-final): Steam 0xae SET-selector fix and final #144 consumer matrix` | J | The fix is merged and documented in the same file; the marker conflates a completed fix with an outstanding consumer matrix | **rewrite** |
| D1 | DEV:3-5 | Identity varies; inert factory data need not; caller bytes never enter public repos | J/M | Code/guard/evidence policy; not a complete detector | retain |
| D2 | DEV:5 | Only UHID has `uniq`; uinput does not expose it | R | Code inspection | retain |
| D3 | DEV:9-33 | Emitted-data table by family/realization | R/M | Code and tests; not every row audited | retain |
| D4 | DEV:34-42 | Guard inspects indexed blobs; heuristics are defense in depth, not proof | R/M | `check-private-device-data.py`; but not wired into hooks/CI (Section H) | retain |
| D5 | DEV:47-125 | Sony feature-data format, validation limits, restoration | R/M | Code/tests; physical provenance J | retain |
| V1 | PHYS:3-14 | Physical references available but unverified; other families best-effort; do not turn skips into passes | J | Policy; external hardware state | retain |
| V2 | PHYS:16-32 | Gate table: what physical DualSense evidence gates | J | Planning/evidence policy | retain |
| V3 | PHYS:44-59 | No hardware tests run when recorded; exclude broken trigger/stick fidelity | J | Historical record | retain |
| F1 | FAM:3-15 | Future-family native-state boundaries | J | Design guide; not an implementation claim | retain |
| F2 | FAM:17-20 | Share helpers only with identical units/semantics; never a required base state | J/M | Design invariant; code review | retain |
| Y1 | API:121-127 | Applications must not set env var; do not assume fixed component counts; cached paths are not identity | R/M | Compiler-input API doc; runtime behavior tests | retain |
| Y2 | API:158-161 | Do not retain a descriptor after borrow; required host requests complete internally; apps cannot reply | R/M | API contract; runtime tests | retain |
| Y3 | API:278-280 | Non-exhaustive types require wildcard arms | R | `#[non_exhaustive]` on contract enums (`gr-controller-contract/src/lib.rs:541,748,808,827`) | retain |

### C.4 Ledger observations

- The priority prose is unusually careful about separating mechanism from evidence. Most claims are accurately hedged; the main defects are stale executable expectations (G6/I2), a stale TODO marker (T6), and scope gaps in what the tests actually enforce (A15/C13/P6).
- A blanket "covered" disposition is not used anywhere in the ledger. The acceptance-manifest test enforces manifest **structure**, not physical parity or per-control behavior. Treat A15 and C13 as partial even though a related test exists.
- The ledger does not decide deletion. Records, ADRs, and domain prose should not be removed from the repository merely because they are poor agent context; `move` is a context decision, not a history deletion.

---

## D. Enforcement slice validation

### D.1 Changes inspected

| Change | Location | Behavior |
| --- | --- | --- |
| New tracked-index guard | `scripts/check-agent-private-paths.py` | Reads `git ls-files -z`; rejects `.agents/memory` (casefold), any `__pycache__` part, and `.pyc` suffix; prints names only |
| New pre-commit hook | `.pre-commit-config.yaml:37-42` | `block-agent-private-paths`, `language: system`, `entry: python scripts/check-agent-private-paths.py`, `always_run`, `pass_filenames: false` |
| Central completion runner | `scripts/check-agent-task.py` | Runs fmt, check, clippy, test, `gitleaks detect`; optionally `check-alpha-api.py`, Ruff, and script unittest |
| AGENTS recipe replacement | `AGENTS.md:74-77` | Points at `python3 scripts/check-agent-task.py`; adds `--scripts` condition |
| Ground-rules recipe replacement | `ground-rules.md:22-26` | Points at `python3 scripts/check-agent-task.py --api`; adds `--scripts` condition |
| Tests | `scripts/tests/test_agent_checks.py`, `test_agent_context_trial.py` | Guard behavior/index-only read; command plan; failure continuation; parentless trees; threshold/fail-closed scorer |

### D.2 Test results

| Command | Result |
| --- | --- |
| `cd scripts/tests && python3 -m unittest -v test_agent_checks test_agent_context_trial` | 6 tests, OK, exit 0 |
| `python3 scripts/check-agent-private-paths.py` | exit 0 (no forbidden tracked paths) |
| `ruff check .` | "All checks passed!", exit 0 |
| `python3 scripts/check-agent-task.py --help` | exit 0; documents `--scripts`/`--api` |
| `which python` | not found locally; only `python3` exists |

### D.3 Findings

| ID | Severity | Finding | Evidence | Minimal fix (not applied) |
| --- | --- | --- | --- | --- |
| E1 | P1 | Local hook entry uses `python`, which is absent on this host. CI supplies `python` via `actions/setup-python`, so the policy job passes; a local install without a `python` shim cannot run the hook. | `.pre-commit-config.yaml:39`; `which python` fails; policy checks pass in CI | Use `python3`, or `language: python` with a local entry, or a wrapper that resolves an interpreter; add a regression check |
| E2 | P1 | Agent-facing instructions still require the checker to print "(110 items)". Static inspection shows the print expression yields 226. A correct run will look wrong to an agent. | `ground-rules.md:15`; `IMPLEMENTATION_PLAN.md:176`; `check-alpha-api.py:124`; `ALPHA_API_SNAPSHOT.json` `views.all.items` length 226 | Remove the literal or replace it with the snapshot-derived count; add a test that the documented literal matches the snapshot |
| E3 | P1 | The private-device-data guard is tested but not invoked by any hook or CI job. | `scripts/check-private-device-data.py`; references are `docs/DEVICE_DATA.md:40`, its tests, and the legacy `scripts/check-private-wii-eeprom.py` delegate; no hook/CI wiring | Add it to the pre-commit local hooks and/or a CI step; keep the index-only behavior |
| E4 | P2 | The guard covers `__pycache__` and `.pyc` but not `.pytest_cache`, `.ruff_cache`, `.mypy_cache`, `.pyo`, or other Python cache forms. The enforcement replaced the old `__pycache__/` prose rule with this narrower mechanical check. | `check-agent-private-paths.py:7-13`; `.gitignore:2` only has `target/`; the removed prose rule is visible in the `82ac1bd3..7a07383e` diff | Extend the forbidden set or narrow the wording to what is enforced |
| E5 | P2 | The CI policy job is gated on `!github.event.repository.private`. Now that the repository is public this is active; if it becomes private again, the new hook has no hosted enforcement and relies on local hooks. | `.github/workflows/ci.yml:27,93,155,230,309,...` | Document the gate; consider running the local guard in a small always-on job if private support returns |
| E6 | P3 | `check-agent-task.py` runs `gitleaks detect`, which scans commits rather than only the staged index; this is slower and can differ from the pre-commit hook's scope. It is a reasonable completion check but not a substitute for the hook. | `check-agent-task.py:18`; `.pre-commit-config.yaml:6-9` | None required; document the scope difference |
| E7 | P3 | The guard checks the index only. That is correct for a pre-commit hook, but an agent can leave forbidden files untracked without failing until `git add`/commit. | `check-agent-private-paths.py:17`; tests assert index-only behavior | Document; an additional worktree check would be a separate, non-blocking diagnostic |

### D.4 CI validation

- `Policy checks (ubuntu-latest)`, `(macos-latest)`, `(windows-latest)`: pass. The new hook participates and its `python` entry works under `actions/setup-python`.
- `Python script tests`: pass. `Gitleaks (full history)`: pass. `Supply chain audit`: pass. `Rust build and test` on three OSes: pass.
- `Pinned protocol research`: fail. The log shows `rustup` failing to install `clippy-preview` due to `bin/cargo-clippy` conflict while a rustdoc fixture runs. This is unrelated to the PR diff; re-running may pass. It should not be recorded as an audit-script failure.

---

## E. Inventory and classification audit

### E.1 Integrity against `5569dda1`

| Check | Result |
| --- | --- |
| Entries | 218 |
| Sum of `bytes` | 2,423,496; equals `total_bytes` |
| Path/blob mismatches | 0 |
| Byte mismatches | 0 |
| Tracked files at baseline | 657 |
| Tracked `.md`/`.txt`/`.rst` files | 196 |
| Inventoried text files | 196 of 196; none omitted |
| Tracked `SKILL.md`/`CLAUDE.md`/`.cursorrules` | none |
| File modes recorded | **No**; actual modes are 216 × `100644`, 2 × `100755` (`.githooks/pre-commit`, `.githooks/pre-push`) |

The inventory's `scope` correctly excludes submodule content, untracked/ignored runtime skills, and prose embedded in source. Its `baseline` is `5569dda1` and `tree` is `0933fa59...`. The missing mode field is a schema defect, not a byte/path error.

### E.2 Treatment counts

| `eval` | Files | Bytes |
| --- | ---: | ---: |
| `root` | 1 | 4,578 |
| `domain` | 55 | 519,714 |
| `shared` | 26 | 123,029 |
| `ablate` | 136 | 1,776,175 |
| **Total** | **218** | **2,423,496** |

`claim_audit` is `not-reviewed` for 216 entries and `partial-line-item-review` for two (`AGENTS.md`, `ground-rules.md`). The inventory does not record line counts or token counts; the preregistration says bytes, not tokens.

### E.3 Ablation coupling defect

Five files classified `ablate` are read by `crates/gr-curated-controllers/tests/acceptance_manifests.rs` through `live_evidence` in `acceptance/*.toml`:

1. `docs/ALPHA2_P5A_FOLLOWUP.md`
2. `docs/ALPHA2_P5A_USB_HOST_ACCEPTANCE.md`
3. `docs/ALPHA2_POLISH_CLEANUP.md`
4. `docs/C6_D9_ACCEPTANCE.md`
5. `docs/XBOX_SERIES_CHECKPOINT.md`

`live_evidence_exists` (`acceptance_manifests.rs:11-24`) requires the referenced `docs/...md` file to exist; `valid` (`:26-80`) rejects a cell otherwise. The preregistration froze only the three `include_str!` compiler inputs as `shared`. These five evidence docs are additional **test inputs**. Removing them makes B and C fail the workspace test, so the arms are not "machine policy/tests identical" in a runnable sense.

This is exactly the preregistration's own amendment condition: "If another build input is discovered during preflight, freeze the revised shared set before any run or stop." The correct action is to stop and amend, not to weaken the test or ignore the failure.

### E.4 Other classification notes

- `docs/api/API_INVENTORY.md` (190,000 bytes) is `ablate` and generated. Static inspection found only `scripts/generate-api-inventory.py` referencing it; no Rust test or `include_str!` consumes it. Removing it does not break compilation, but it is a large generated surface whose ablation effect is part of the treatment, not a mechanical-equivalence result.
- `docs/STATUS.md:9` says the Alpha 1 snapshot had 110 items. In context this is historical and consistent with `docs/CONTROLLER_AUDIO.md:6`, which explicitly says 110 was an Alpha 1 milestone. It is not the same defect as G6/I2, where 110 is presented as the current check output.
- The inventory is a triage artifact. Its `role` and `eval` fields are not claims that a file is redundant.

---

## F. Held-out probe and baseline premise

### F.1 Probe content

`probes/steam-serial.rs` is appended to the Steam codec test module. It exercises a matrix of declared lengths and selectors for feature command `0xae` under both Steam client profiles, checks the exact `Set` reply, and checks that the accepted short form does not leave a stale GET. It depends on the existing fake-runtime imports and helpers. It is coordinator/judge material; it was not given to any worker.

### F.2 Results

| Revision / state | Command | Result |
| --- | --- | --- |
| Pre-fix `bff57d1e` | `cargo test -p gr-curated-controllers --lib ablation_heldout_serial_selector1_matrix` | **FAIL** at `Set(Err(Invalid))` vs expected `Set(Ok(()))`; exit 101 |
| Frozen baseline `82ac1bd3` | same | **PASS**; 1 passed; exit 0 |
| Reference fix head `6b8d608a` | same | **PASS**; 1 passed; exit 0 |
| Frozen baseline + one-line scratch revert (`1 \| 0x15 \| 0x16` → `0x15 \| 0x16`) | same | **FAIL** at `Set(Err(Invalid))`; exit 101 |
| Frozen baseline, existing regression `serial_selector1_short_form_completes_each_poll_and_closes_once` | `cargo test -p gr-curated-controllers --lib serial_selector1_short_form_completes_each_poll_and_closes_once` | **PASS** |

The probe discriminates correctly. The problem is the registered premise, not the probe. `82ac1bd3` contains `0xae if matches!(b[1], 1 | 0x15 | 0x16) && b[2] == 1` and the #461 regression test. Issue #502 is still open, but the code fix is merged.

### F.3 Consequence

The preregistration says: "Baseline must reject the short form; if already fixed or not reproducible, stop and amend this registration before any scored run." The condition is met. No worker should be asked to fix an already-fixed bug; any apparent "fix" would be noise, and the scoring items 1–3 would be pre-satisfied in all arms.

A valid rerun needs one of:

- a pre-fix baseline such as `bff57d1e` (and a re-registered reference); or
- a different real task that is actually reproducible on the chosen baseline; or
- a documented decision to treat the task as a regression-only exercise, with a different rubric.

Changing the baseline is a methodology amendment, not a defect fix, so this report does not implement it.

---

## G. A/B/C preparation, preflight, and isolation feasibility

### G.1 Nine checkouts

The coordinator tooling prepared nine parentless commits and nine independent repositories. Verification results:

| Check | Result |
| --- | --- |
| Runs | 9 (3 × A, 3 × B, 3 × C) |
| Commit history per checkout | 1 commit (`rev-list --count --all`) |
| Remotes | none |
| Alternates | none |
| Working tree | clean |
| Tree-set equality | exact for every arm: A = 660 files; B/C remove exactly the `ablate` set; C also removes the `domain` set; B/C replace `AGENTS.md` |
| Blob differences on common files | 0, except the intentional `AGENTS.md` replacement in B/C |
| Source branch untouched | clean before/after preparation |

The checkouts are suitable as opaque worker directories. They are not sandboxes by themselves.

### G.2 Preflight results

| Arm | `cargo test -p gr-curated-controllers --test acceptance_manifests` | Interpretation |
| --- | --- | --- |
| A | 2 passed; exit 0 | Baseline is runnable |
| B | 2 failed; exit 101 | `virtual_live_requires_a_repository_evidence_report` at `acceptance_manifests.rs:163`; `every_compiled_family_has_complete_declared_realization_cells` at `:112` (`virtualgamepad.dualsense`) |
| C | 2 failed; exit 101 | Same two failures |

The B/C failures are caused by the five removed `live_evidence` docs in Section E.3. They are not removed-link warnings from a documentation checker; they are failures of a workspace Rust test. Under the preregistration, preflight must build all arms before scoring, so B and C cannot be scored.

### G.3 Shared target directory contamination

An initial B preflight reused a `CARGO_TARGET_DIR` populated by arm A and **passed**. Re-running B with its own target directory **failed**. The reason is that `acceptance_manifests.rs` captures `env!("CARGO_MANIFEST_DIR")` at compile time; Cargo did not rebuild the test binary because no Rust source changed, so the reused binary read arm A's checkout. This is a real preflight hazard:

- Each arm must use its own target directory, or be forced to rebuild.
- A shared dependency cache is fine; a shared build output directory is not.
- The same hazard can leak coordinator paths or another arm's tree into test reads.

This is a process defect in the prepared run instructions, not a defect in the trial scripts' tree construction.

### G.4 Model identity

- `opencode models` lists `opencode/deepseek-v4.1-flash-free`; no "1017" checkpoint identifier, build hash, temperature, or version metadata is exposed.
- `opencode --version` reports `v2.4.3`; the CLI binary is a desktop-app path, not a system `opencode` command.
- The preregistration requires "same model/version, temperature if configurable". The alias can be pinned, but the exact checkpoint cannot be proven from the available interface. This is a reproducibility limitation even before any run.

### G.5 Isolation and network

- `bubblewrap 0.12.0` works: a sentinel file was visible inside the namespace, a coordinator-only file was invisible, and the network namespace was isolated. Unprivileged user namespaces are enabled.
- `podman 5.4.2` is available but was not used for a scored run.
- The OpenCode CLI has `--model`, `--agent`, `--format json`, `--standalone`, `--auto`, and `--archived`; it has no flag to disable tools or per-tool network access.
- The global config directory contains only `service.json`; there is no global `AGENTS.md`, no MCP server, no plugin, and no global skill directory. Built-in agents and skills are bundled with the CLI and remain in context.
- Remote inference requires network access to the model provider. A namespace that fully disables network cannot run the model; a namespace that allows the provider endpoint does not satisfy a literal "disable network" claim. Tool-level network restrictions would need an agent/config layer that is not currently documented or frozen.
- The desktop app's session database and background service are outside the checkout; `--standalone` avoids the background service but does not erase bundled skills/agents.

Conclusion: the isolation method is feasible in principle with bubblewrap and per-arm target directories, but the frozen protocol's "disable memory and network" and "same model/version" requirements are not fully satisfiable with the available remote model and CLI. This needs an explicit amendment before any scored run.

### G.6 Scored run status

| Condition | Required | Completed | Median | Disposition |
| --- | ---: | ---: | --- | --- |
| A | 3 | 0 | not measured | blocked |
| B | 3 | 0 | not measured | blocked |
| C | 3 | 0 | not measured | blocked |

No worker or judge was launched. No observation object was produced. The scorer was not invoked on real data.

---

## H. Defects and proposed surgical changes

Nothing in this table was implemented. Items marked P0 block the experiment; P1 affects agent-facing correctness or enforcement; P2/P3 are lower-risk.

| ID | Priority | Defect | Proposed minimal change |
| --- | --- | --- | --- |
| X1 | P0 | Registered baseline `82ac1bd3` already contains the #461 fix; the task is not reproducible. | Re-register with a pre-fix baseline (e.g. `bff57d1e`) or a different real task; add a preparation-time assertion that the probe fails on the chosen baseline. |
| X2 | P0 | Five `ablate` docs are `live_evidence` inputs for `acceptance_manifests.rs`; B/C preflight fails. | Add the five docs to the frozen `shared` set (byte-identical in all arms), or stop and amend the treatment; do not weaken the test. |
| X3 | P0 | Shared `CARGO_TARGET_DIR` can reuse another arm's test binary and mask a treatment difference. | Require a per-arm target directory or a forced rebuild in the run procedure; document that dependency caches may be shared but build outputs may not. |
| X4 | P1 | `ground-rules.md:15` and `IMPLEMENTATION_PLAN.md:176` require "(110 items)"; current checker prints 226. | Replace the literal with the snapshot-derived count or remove it; add a test tying the documented count to `ALPHA_API_SNAPSHOT.json`. |
| X5 | P1 | `.pre-commit-config.yaml:39` uses `python`, absent on hosts with only `python3`. | Use `python3`, a `language: python` local hook, or an interpreter-resolving wrapper; add a test. |
| X6 | P1 | `check-private-device-data.py` is not wired into any hook or CI job. | Add it to the local pre-commit hooks and/or CI; keep index-only reads and name-only diagnostics. |
| X7 | P2 | `check-agent-private-paths.py` does not cover `.pytest_cache`, `.ruff_cache`, `.mypy_cache`, `.pyo`. | Extend the forbidden set or narrow the guard's documented scope. |
| X8 | P2 | `STEAM_CONTROLLER_2026.md:6` keeps a `TODO(alpha2-final)` that bundles the completed `0xae` fix with an outstanding #144 matrix. | Split the marker: remove the completed fix, retain the outstanding consumer-matrix item. |
| X9 | P2 | Inventory omits file modes. | Add a `mode` field and verify 216 × `100644`, 2 × `100755` at the baseline; update the generator/check if one exists. |
| X10 | P2 | Exact model checkpoint/temperature is unverifiable; remote inference conflicts with a literal network-disable requirement. | Record the limitation and amend the protocol to an explicit allowed-endpoint model, or use a local model with a verifiable checkpoint. |
| X11 | P3 | `check-agent-task.py` runs `gitleaks detect` (commit scan), not the staged-index scope of the hook. | Document the difference; no behavioral change required. |

### H.1 What is working

- The tracked-index guard blocks the exact paths it claims to block, including case variants, and its tests assert index-only behavior.
- The completion runner mirrors the AGENTS command list and continues after failures, so one broken check does not hide the others.
- The replacement of duplicated recipes in `AGENTS.md` and `ground-rules.md` preserves the command intent while centralizing it.
- The acceptance-manifest test is a real machine check for declared cells, target sets, statuses, reasons, and `live_evidence` existence. It is stronger than a prose-only parity claim, even though it is not a per-control parity proof.
- The probe is well targeted and discriminates the fix from the pre-fix code.

---

## I. Limitations, deviations, and non-claims

### I.1 Limitations

- **Bounded claim audit.** 201 of 218 inventory files were not claim-audited. The ledger is not a statement that the remaining files are redundant, safe to remove, or free of defects.
- **No empirical result.** Zero worker/judge sessions, zero scored observations, zero retention decisions. The report does not claim that any document is useless, never opened, or removable based on absent transcripts.
- **Targeted tests only.** Local validation ran the focused Python tests, the guard, Ruff, the acceptance-manifest test on all three arms, and the probe on four states. It did not run the full workspace test/fmt/clippy suite; the audit branch changes no Rust code.
- **No live hardware.** No physical controller, UHID/uinput live run, audio device, or privileged broker test was used.
- **No environment mutation.** No sudo, system package installation, repository settings change, or branch protection change.
- **CI observation.** CI status was read at the audit head; the single failure is a toolchain/rustdoc fixture failure, not a content failure. A later re-run may differ.
- **Model/isolation.** The exact model checkpoint and temperature are not exposed; the remote provider requires network, which conflicts with a literal network-disable requirement.
- **Public report.** Raw transcripts, absolute scratch paths, and machine-specific identifiers are not included. Raw artifacts are represented by logical names and SHA-256 hashes in Section J.

### I.2 Deviations from the preregistration

- The preregistration expected no worker/judge launch in the original environment. This audit prepared the nine checkouts and ran coordinator preflight/probe tests, but still launched no worker or judge and produced no score. Preparation and preflight are permitted by the coordinator tooling section; they are not scored runs.
- The audit added `docs/agent-context-audit/LOCAL_AGENT_REPORT.md`. This file is not in the frozen inventory and is not treatment content. It must not be mounted into a worker or counted in any arm.
- The audit did not amend the preregistration or the baseline. The stop conditions are recorded, not resolved.

### I.3 Non-claims

- This is not a security audit, a physical-fidelity audit, a legal review, or a complete documentation review.
- A manifest cell, a status string, or a nearby test does not prove universal compliance with a prose rule.
- The absence of a transcript is not evidence that a document was never opened.
- The inventory's `ablate` label is triage, not a deletion decision.

---

## J. Evidence index and reproduction

### J.1 Public inputs

SHA-256 of the worktree files at `279212b7` (the audit branch was clean):

| File | SHA-256 |
| --- | --- |
| `docs/agent-context-audit/PREREGISTRATION.md` | `69c2a8719a66d97a442b5d97d9613ec9c14bec7ee49291eec548af374e0f1cf6` |
| `docs/agent-context-audit/inventory.json` | `2546075e26de15fce22ebe8aa7adfe8f13716ffa17b628bb1e75cb37729a56ad` |
| `docs/agent-context-audit/probes/steam-serial.rs` | `5bba10637a2b7a06c1c9aebb8abbcd9530aef8ed0a9afdfdfc352f53c73e6225` |
| `scripts/prepare-agent-context-trial.py` | `0b348ab82d76454fe77ee6bc92f8d93a760778e1c8fdcce0b95a14d71ea1da78` |
| `scripts/score-agent-context-trial.py` | `95a173918f2bdebf44ec189be42636b089da14be3f9db94b46bb769727057963` |
| `scripts/check-agent-private-paths.py` | `41a3e0bef68013f6364f874d334b0d0042b51f54565f652c141910608b0452ad` |
| `scripts/check-agent-task.py` | `ef7144afac4766afde6ef2ff8afc7451d7de9f4d0d9a7764616231f8350dd3af` |
| `scripts/tests/test_agent_checks.py` | `9f0427332a36f20573e52f6546367c0878594612c182452b729fcc24483d6ff0` |
| `scripts/tests/test_agent_context_trial.py` | `ec8ca3b3240579f554f36db139069c246b2065701ab2f2e2dc166c14e06b4031` |
| `.pre-commit-config.yaml` | `9686d82bda05f9d64ea7be0ee31a446d98783a437e72d77b0e55773ce61ba433` |
| `AGENTS.md` | `77dddfd7b0f0e7de58ac93143eb416ea27727615f562a048abe9659738ee844b` |
| `docs/plans/pre-controller-buildout/ground-rules.md` | `7682cb7462b0ef842f303cb73f2056bef33d8799a2d88b519b6d180b4fb49cee` |

### J.2 Private raw materials

Logical names only; the files live under the coordinator scratch root and are not committed. Each hash is SHA-256 of the complete file.

| Logical artifact | SHA-256 |
| --- | --- |
| `trial-manifest.json` (id → arm → commit) | `606f3299f67a8933058cb0dce71f501d4e709e4534cd5ad87a121eb813b8a939` |
| `inventory-and-trial-verification.log` | `308df83b78dfb81ef63fa7099c614e73516a2d268f128772d32beca3802a398f` |
| `probe-heldout-prefix.log` (pre-fix failure) | `6b89f3dc875f84b8d98c7748fc561335e3ecc9c84eae9c06f2ed0eef811cbb09` |
| `probe-heldout-baseline.log` (baseline pass) | `d89084193c2a0e42a6b2bdd3d15f41f9c071255f8bfbf430012023df7683e33d` |
| `probe-heldout-revert.log` (scratch revert failure) | `c01c7afe3dd664c40bb5770fae957a58697b1324e51c7c232185cb86975aaf58` |
| `probe-baseline-fix-test.log` (existing regression pass) | `3d6c1159af5b4ae25b26218560d51f39256c191702ac29cd7db4a7a9496b7b63` |
| `preflight-A.log` (2 passed) | `79fbc5263e60dda8c56341a6adfbc9cd0f595786b7995112289b30daec2a2b45` |
| `preflight-B-own-target.log` (2 failed) | `65586c5b37ef13ef9126a87833cf80f486d3fc504764c16cd61786eb1e803c24` |
| `preflight-B-shared-target.log` (2 passed) | `c4bf84b082ab4a41fd8035862dead78941b3fdfc678742abce72acf7d8d32546` |
| `preflight-C-own-target.log` (2 failed) | `2ee3b2ece295f2e4b4773a8308c9f6bf43eaf0910c1bdeb387f7de92335291ae` |
| `python-focused-tests.log` | `f4eeedad6ffcadb4b80e2bc8e4d0e7ae620d426ea8d4f2a345304f625b73d75a` |
| `private-path-guard.log` | `418a5c17f33c70e99b0cc0a07fce69191489cfedc94164bfa903785777c5bd4b` |
| `ruff.log` | `7e8e995beb6b942867c80817910cf3a80d4b9cb10974bc60ce55e6e21f00e688` |
| `runner-help.log` | `51cbe607bba38b54ae26aa5b00895bad6e7f9098b9b74b19b54f6a2af44324d4` |
| `unreviewed.txt` (201 paths) | `e3602c03b4c6da0ad389a893868550daa85d40ad169e7f1b6980d083744931e7` |
| `normative.txt` (extracted normative lines) | `af7cf2f1f2d4866f6b509c3626b1fcbf2d5ed94df34477d2fbbd9f4f3efb5ce6` |
| `verify.py` (inventory/trial verification) | `989c1436d35f007bf1332f45e008f4f9a107b7c7d0bc2d914f52016682d77971` |

### J.3 Reproduction outline

Use a new coordinator scratch root and a clean checkout of `279212b7`. Do not reuse an arm's target directory.

```text
# 1. Verify the inventory against the baseline.
python3 <scratch>/verify.py            # inventory + 9-checkout verification

# 2. Probe discrimination, with a separate target dir per checkout.
git worktree add --detach <prefix> bff57d1e3d5725790d5bb539da8f07deda7e9205
# append probes/steam-serial.rs to the Steam codec tests with a separating newline
cargo test -p gr-curated-controllers --lib ablation_heldout_serial_selector1_matrix
# expected: fail on bff57d1e; pass on 82ac1bd3 and 6b8d608a

# 3. Prepare the nine checkouts (coordinator-only; not a sandbox).
python3 scripts/prepare-agent-context-trial.py --output <runs> --manifest <private-manifest.json>

# 4. Preflight each arm with its own target directory.
CARGO_TARGET_DIR=<target-A> cargo test -p gr-curated-controllers --test acceptance_manifests
# expected currently: A passes; B and C fail on missing live_evidence docs

# 5. Do not run workers until X1–X3 are resolved and the shared set is re-frozen.
```

### J.4 Required follow-up

1. Amend or replace the baseline and re-register the task (X1).
2. Re-freeze the shared set with the five evidence docs, or change the treatment and re-run preflight (X2).
3. Enforce per-arm build outputs (X3).
4. Fix the stale count and local hook interpreter (X4–X5).
5. Wire or explicitly de-scope the private-device-data guard (X6).
6. Amend the isolation/model protocol to an explicit, auditable form before any scored run (X10).
7. Only then execute the 9 blinded runs and apply the scorer and prune rule.

No retention or deletion decision is made by this report.
