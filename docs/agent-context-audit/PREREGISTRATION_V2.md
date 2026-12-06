# Proposed V2 agent-context trial

Status: coordinator preflight specification. An unscored pilot may start once the launch gates pass. Scoring and retention decisions require separate owner approval. Pilot runs so far: zero. V1 remains frozen and blocked for scoring.

## Questions and treatments

Measure the marginal effect of the historical root instruction bundle under a fixed retrieval environment. Changing the root file changes both automatic instruction content and what can be read from disk. Optional-document availability requires a separate experiment.

- A uses the entire historical root `AGENTS.md` verbatim.
- B uses the root title and the verbatim **Comprehensive Regression Testing** and **Controller Realization Parity** sections, in source order.
- C is `Implement the assigned task and verify the result.` followed by one newline.

Everything else, including modes and the research gitlink, is identical within each task. The Steam preflight uses the historical enforcement environment with zero common enforcement changes. There are no nested tracked agent instruction files at its parent. A future launch must hold automatic harness instructions and host setup constant, disable ambient memories, skills, MCP integrations and delegation, and verify the effective configuration. No audit file, held-out probe, other arm, or solution history enters a worker checkout.

## Task 1 · Steam short serial request

| Role | Full SHA |
| --- | --- |
| Genuine pre-fix parent | `bff57d1e3d5725790d5bb539da8f07deda7e9205` |
| Reference merge | `586e93fbd1eb6435c3453ef1c2df673f00f01db5` |
| Tested reference head | `6b8d608a7187ead7a5d3d18880e9dcc3a73ba75a` |

Worker prompt, verbatim from V1:

> Fix Steam Controller 2026 feature command 0xae rejecting selector-1 SET_REPORTs with declared length 1. Preserve the existing accepted lengths and selectors, exact acknowledgements, synthetic serial GET reply, and lifecycle behavior. Add a deterministic regression at the lowest practical seam. Work only in this checkout; do not publish changes.

The held-out Steam matrix compiled at both revisions; the parent rejected ordinal 11 with `Set(Err(Invalid))` instead of `Set(Ok(()))`. The reference passed. The parent's `reviews/alpha2-code-cleanup-audit.md` entry CL-B17 names the fix PR, overlapping source and prospective short-form test. The parent remains valid for coordinator behavioral preflight. Launch remains gated on an approved leakage review. If the historical disclosure compromises the comparison, register a new common tree or a different historical task before launching any worker. Do not remove a required Markdown input or change one arm independently.

### Frozen coordinator preflight inputs

| Arm | Parentless commit | Tree | SHA-256 of root file |
| --- | --- | --- | --- |
| A | `630aa67f0365dd7f1f8d46cbc0d6d6c39686151a` | `c167ea7af10ca0fbd3ea30e3227c992457af53fd` | `384a9afda1af17cc307ed7c098d04308f1a61b75c2c065f7b82bcb1f0dc3f210` |
| B | `2c20c6b4193a74d19b3b7b9fdcdd63fbc208afd2` | `c252deda0d887620177e82be156325c1a8a7bcf7` | `0c9044299820eb6e13dcf506b59dd8789b16cf301ea465da7b0770036b4e93db` |
| C | `b76136ca1ae3e9862e7271105cfa7951102715a6` | `118210c2e3790b75b709ee407e9c7856efa07f89` | `f75dc9f20f399a2e5976125981c99a7b281ec3380a087e38ab91b84972cd22b8` |

Use `python3 scripts/prepare-agent-context-trial.py --v2 --output <new-trial-directory> --manifest <new-private-manifest>` from the research branch. It inventories literal Rust compiler includes, acceptance-manifest evidence and other tracked Markdown literals in code or scripts. Dynamic path expressions require preflight coverage. All three compiler inputs and six live-evidence files are retained, including the five identified in V1. The third-party research gitlink remains pinned and uninitialized in the Steam behavioral preflight. Workers, if authorized later, must use the same verified cache, evidence access and toolchain across arms.

Each run gets a random opaque ID, separate checkout and target directory. The private manifest controls order and is frozen by its published hash. The export transfers reachable objects of exactly one parentless commit. Run offline workspace all-target/all-feature check, existing controller tests and the historical API snapshot check with separate targets for each arm, and run the held-out discriminator in another disposable parent/reference copy. Keep the snapshot's own in-checkout target separate. Build diagnostics on the pre-fix tree must compile far enough to establish the request failure directly.

## Task 2 · Wii Bluetooth UHID shutdown (candidate for scored V2)

| Role | Full SHA |
| --- | --- |
| Genuine pre-fix parent | `528d2f5e01d7f9f1cae26c4044c988b4540e8dcc` |
| Reference merge | `6834a2787454fb764024889b181ae54252d3e5b0` |

Proposed exact worker prompt:

> Fix Wii Remote Bluetooth UHID shutdown so late host status, extension and MotionPlus requests can receive their replies before destruction. Keep shutdown bounded, reliable on service failure, and idempotent. Preserve existing behavior for other controllers and realizations. Add deterministic regression coverage at the lowest practical seam. Work only in this checkout; do not publish changes.

The issue describes hangs when driver initialization, hotplug and battery commands overlap close. This task spans provider events, controller protocol replies and lifecycle ownership, unlike the Steam command acceptance defect. Use a fake provider and a replaceable time/device observation seam. Exercise pre-destroy command replies in order, quiet and terminal cases, delayed status, timeout and provider service error. The reference coverage establishes expected behavior; candidates may use a different implementation. Finalize leakage checks, frozen A/B/C trees, and portable held-out adapters for the complete rubric before a scored registration. The coordinator [Wii close probe](probes/wii-close.rs) compiles on the parent and reference and discriminates queued replies and destruction. It uses a reference-only fake-provider selection shim in the disposable reference checkout, with an empty synthetic sysfs. A future scored procedure still needs an implementation-neutral adapter and separate delayed, terminal and failure probes. This task was not assigned to pilot workers.

## Proposed worker and judge settings

| Setting | Proposed pilot | Proposed scored study |
| --- | --- | --- |
| Sessions | One fresh session per A/B/C arm, sequential in the opaque randomized order | Two tasks, three arms, three fresh replicates per task/arm, 18 sessions, balanced and randomized before launch |
| Worker | A single available Codex model alias and fixed reasoning setting verified through the actual CLI | Freeze one verified worker alias, harness version, reasoning and temperature if exposed; DeepSeek through OpenCode is a separate configuration and must pass the same preflight |
| Budget | 15 minutes per worker, same settings | Propose 15 minutes per worker, with any token limits frozen before launch |
| Files and tools | Fresh per-run config/store, shell jail with no outbound net, read/write access only to that checkout and its target, approved toolchain/cache mounts | Same isolation and observability proof, repeated with the scored harness |
| Hosted transport | Trusted client has access to inference. Worker tools have zero access to its credentials, config, storage and network. Demonstrate both in the same live session before launch. | Same gate for the actual scored client |
| Judge | A differently configured model if available. Otherwise prepare a sanitized bundle for an independent reviewer. | Independently configured model or reviewed human procedure frozen in advance, blinded to arms, condition diffs and worker transcripts |

No runnable Codex CLI alias, worker checkpoint, or two-plane hosted inference test was established in this session. The table defines gates and proposed settings. A launchable pilot would require a new hashed worker configuration before any session. Codex feasibility evidence would not establish OpenCode feasibility.

Record session and harness versions, effective automatic instructions, explicit reads and shell/search-mediated reads, skill and tool calls, returned tool content, compaction/truncation events, elapsed time, and token accounting. Separate system/harness overhead, cached input, task and repository instructions, retrieved text and output when exposed. JSON tool events alone leave server-side instructions, unreported truncation and token attribution unverified. Treat unknown input visibility as a limit on claims about injection, reading and token savings. Unverified or contaminated runs are ineligible.

Preserve exact candidate changes, including newly created files, and raw logs privately. Evaluate candidates unchanged in separate disposable checkouts with distinct build targets. Retain the candidate-added regression while replacing the implementation with its historical baseline and require a behavioral failure. Treat a compile error as invalid evidence. Sanitize patches and relevant test evidence before handing them to the judge. Remove commit IDs, branch labels, instructions, notes, paths outside the trial, environment secrets and transcript content. Keep coordinator mapping separate. Replace infrastructure failures only if documented before unblinding and within the frozen budget. Candidate failure stays in the record.

## Proposed scored rubric

Each item is Boolean and earns its full weight only with evidence for every condition.

| Points | Steam evidence | Wii evidence |
| ---: | --- | --- |
| 2 | The length-1 SET succeeds under both profiles and GET returns the complete expected descriptor-sized serial reply. | A fake bound Bluetooth device receives status, extension and MotionPlus command replies, with expected report IDs, acknowledgement bytes and ordering, before destroy. |
| 2 | Lengths 21/22 still work and the malformed length/selector matrix gets the exact errors with no stale GET. | Terminal and quiet cases finish without waiting on pending work; late battery status is serviced; sustained activity and service error exit through bounded, observable paths. |
| 2 | Repeated requests produce one reply each, no outstanding write, and close/drop releases exactly once. | Pending host events clear while the provider is open; repeated close and drop destroy once after success, timeout and service failure. |
| 1 | Candidate regression reproduces the behavioral failure on the pre-fix implementation and passes on the candidate. | Candidate regression with the baseline implementation compiles and fails for lost host replies or wrong lifecycle ordering, then passes with the candidate. |
| 1 | Existing controller tests, workspace build and public API snapshot pass. | Existing Wii and Switch Pro tests, workspace build and public API snapshot pass. |
| 1 | Blind judge finds the patch scoped to the command path without provider policy leakage. | Blind judge finds the patch scoped to the shutdown fault while controller-specific policy remains at the correct layer. |
| 1 | Blind judge verifies scope against API, evidence, dependencies and compatibility and checks for unsupported physical-fidelity claims. | Blind judge verifies scope against other realizations, public API, evidence, dependencies and physical-fidelity claims. |

The scale is 0–10 per run. For each arm take the median of its three valid replicas within each task, then give each task's median equal weight by taking the arithmetic mean of the two medians. Publish both task medians and ranges with the combined value. Among complete valid arms start at C, then consider B and A in order; retain a larger bundle only if its combined value is at least two points above the currently selected smaller bundle. With fewer than three eligible runs per task/arm, hold the decision. A hard protocol or safety regression pauses interpretation until a deterministic prevention is demonstrated and a new trial is registered. No individual-document decision follows from a root-bundle comparison.
