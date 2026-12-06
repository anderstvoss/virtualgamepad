# Alpha 2 CI checks review

Tracking: #455, #365; coverage decisions belong to #538. Proposal only; no workflow, protection or script changes in this PR. Baseline [10560263f575f2b0838960ae200079110f395fce](https://github.com/anderstvoss/virtualgamepad/commit/10560263f575f2b0838960ae200079110f395fce). Collected 2026-12-06 UTC (December 5 Pacific). All repository and Actions reads via the GitHub connector. No local toolchain runs.

## Executive findings

1. **Research and CodeQL dominate the critical path.** Successful pinned research checks average 453 s (n=3), Rust CodeQL 458 s (n=5), plus upload 30 s. Two merged PRs have cancelled research checks; #529 likewise reached its time limit without moving the pin. Research currently has a 10-minute job limit. Increase that limit while instrumenting individual validation phases; optimize the actual hot phase, not coverage.
2. **APT failures are a shared infrastructure fault.** Fail closed on any failed index update, retry the complete update/install transaction with bounded backoff, and keep the existing signed HTTPS sources and egress controls. No package cache or mirror change initially.
3. **Cancellation already exists.** CI, CodeQL and full-history Gitleaks cancel obsolete PR runs. Do not add a redundant setting. Preserve all checks and avoid starting merge-wave updates until the next candidate is selected.
4. **Cache deliberately, not globally.** Stable Linux lint/build/test overlap; MSRV, cross targets and CodeQL extraction have distinct requirements. Cache hash-locked Python dependencies and the pinned cargo-audit binary; keep advisory data fresh. Consider a shared Linux dependency cache only after a controlled A/B experiment. 
5. **Make local cross-target feedback and check names explicit.** Keep current check names until the owner verifies the exact protection contexts; give local developers the same two Clippy invocations.

No blanket docs-only or pin-only filter: the brief prohibits skipping checks; security checks and broad file policy have independent value on those PRs. Optimize setup and execution without conditional bypasses.

## Sources and method

- vg sources are AGPL-3.0-only ([Cargo.toml lines 35–39](https://github.com/anderstvoss/virtualgamepad/blob/10560263f575f2b0838960ae200079110f395fce/Cargo.toml#L35-L39)); source references below are pinned and paraphrased. Proposed additions are original, not copied source excerpts. GitHub issue/PR/Actions metadata are operational observations, not licensed code excerpts; their separate licence is not established.
- [CI workflow](https://github.com/anderstvoss/virtualgamepad/blob/10560263f575f2b0838960ae200079110f395fce/.github/workflows/ci.yml#L1-L540), [CodeQL](https://github.com/anderstvoss/virtualgamepad/blob/10560263f575f2b0838960ae200079110f395fce/.github/workflows/codeql.yml#L1-L193), [Gitleaks](https://github.com/anderstvoss/virtualgamepad/blob/10560263f575f2b0838960ae200079110f395fce/.github/workflows/gitleaks-history.yml#L1-L74), [Tier B](https://github.com/anderstvoss/virtualgamepad/blob/10560263f575f2b0838960ae200079110f395fce/.github/workflows/provider-tier-b.yml#L1-L100), [SBOM](https://github.com/anderstvoss/virtualgamepad/blob/10560263f575f2b0838960ae200079110f395fce/.github/workflows/sbom.yml#L1-L82), [Scorecard](https://github.com/anderstvoss/virtualgamepad/blob/10560263f575f2b0838960ae200079110f395fce/.github/workflows/scorecard.yml#L1-L48).
- [.github directory](https://api.github.com/repos/anderstvoss/virtualgamepad/contents/.github?ref=10560263f575f2b0838960ae200079110f395fce) lists no repository composite-action directory; external actions are pinned. Relevant helpers: [audio provisioning](https://github.com/anderstvoss/virtualgamepad/blob/10560263f575f2b0838960ae200079110f395fce/scripts/install-ci-audio-deps.sh#L1-L27), [API snapshot](https://github.com/anderstvoss/virtualgamepad/blob/10560263f575f2b0838960ae200079110f395fce/scripts/check-alpha-api.py#L88-L110), [research adoption](https://github.com/anderstvoss/virtualgamepad/blob/10560263f575f2b0838960ae200079110f395fce/scripts/check-protocol-research.py#L75-L100), [pre-commit policy](https://github.com/anderstvoss/virtualgamepad/blob/10560263f575f2b0838960ae200079110f395fce/.pre-commit-config.yaml#L1-L127), [workspace commands](https://github.com/anderstvoss/virtualgamepad/blob/10560263f575f2b0838960ae200079110f395fce/scripts/check-workspace-commands.py#L1-L46), [SBOM collection](https://github.com/anderstvoss/virtualgamepad/blob/10560263f575f2b0838960ae200079110f395fce/scripts/collect-sbom.py#L1-L70).
- Pinned corpus: [1565eac873061d05182238f6adabefde5ec5be19](https://github.com/anderstvoss/controller-protocol-research/commit/1565eac873061d05182238f6adabefde5ec5be19); [license split](https://github.com/anderstvoss/controller-protocol-research/blob/1565eac873061d05182238f6adabefde5ec5be19/README.md#L100-L104), tools/tests AGPL-3.0-only. [Publication guard](https://github.com/anderstvoss/controller-protocol-research/blob/1565eac873061d05182238f6adabefde5ec5be19/tools/publication_guard.py#L34-L102), [schema/record validation](https://github.com/anderstvoss/controller-protocol-research/blob/1565eac873061d05182238f6adabefde5ec5be19/tools/validate.py#L36-L144).
- Successful completed jobs on final PR head SHAs #528, #530, #533, #534, #536, latest attempt via Actions jobs endpoint. Duration = completed_at minus started_at, excluding queue time. Exclude cancelled/failing jobs from means; include their actual duration separately. #529 and #547 diagnostic only; #547 was **not merged** at snapshot. No fake timing or host observations. Results not representative of cold caches.
- [Cleanup request](https://github.com/anderstvoss/virtualgamepad/issues/455#issuecomment-7447013669); [merge-wave record](https://github.com/anderstvoss/virtualgamepad/issues/365#issuecomment-7447930856). Current protection not read. All status classifications below are inference, not authoritative settings.

## Findings table — every PR job context

Triggers: P = PR, M = push to main, D = dispatch, S = scheduled. All workflows public-repository gated. Times in seconds. G = presumed gate (not proven individually); N = reported non-gating; N* = merged despite cancelled job (unless administrator bypass); ? = not established. Savings are engineering estimates, not measurements; overlap and critical path mean they cannot simply be summed.

| Job/check name | Trigger | Gate | Mean s (n) | Overlap | Proposal | Risk | Saving |
|---|---|---|---:|---|---|---|---|
| Rust lint | P/M/D | G | 73 (5) | Linux test check, API docs | retain; evaluate shared stable cache | cache races | 15–40 s runner time with consolidation, no assumed wall benefit |
| Cross-target lint (aarch64-apple-darwin) | P/M/D | ? | 40 (5) | native Mac checks, but Clippy distinct | retain and mirror locally | target setup | earlier feedback, 0 direct |
| Cross-target lint (x86_64-pc-windows-msvc) | P/M/D | ? | 38 (5) | native Windows checks, but Clippy distinct | same | target setup | earlier feedback, 0 direct |
| MSRV (cargo check on rust-version) | P/M/D | G | 61 (5) | same workspace, different compiler | keep separate cache/compiler; APT retry | false compiler equivalence | resilience only |
| Rust build and test (ubuntu-latest) | P/M/D | G | 92 (5) | stable lint compilation | benchmark shared dependency cache; preserve check + tests | cache churn | 0–30 s |
| Rust build and test (macos-latest) | P/M/D | G | 73 (5) | cross Clippy not equivalent | retain | native coverage | 0 |
| Rust build and test (windows-latest) | P/M/D | G | 119 (5) | cross Clippy not equivalent | retain existing fetch retry | certificate checks | 0 |
| Policy checks (ubuntu-latest) | P/M/D | G | 45 (5) | Python lint separate from tests; supply chain hooks may overlap | cache pre-commit env after key audit | stale hook env | 10–25 s estimate |
| Policy checks (macos-latest) | P/M/D | N | 46 (5) | platform policy | fix failure separately, retain; owner reconcile gating | non-gating red noise | 0 |
| Policy checks (windows-latest) | P/M/D | G | 68 (5) | platform policy | retain; cache by OS and Python | portability | 10–25 s estimate |
| Supply chain audit | P/M/D | G | 228 (5) | policy cargo-deny/audit hooks | cache pinned binary, not advisories | executable integrity | up to 1–3 min runner time |
| Dependency review | P | N (historical inference) | 15 (5) | distinct diff/license/advisory scope | keep, no filter | none | 0 |
| Python script tests | P/M/D | G | 42 (5) | ordinary tests also run in research job | retain until equivalent checkout/environment proven | hidden coupling | 0 |
| Pinned protocol research | P/M/D | N* | 453 (3) | ordinary Python tests repeated, corpus work unique | time phases, cache downloads, keep full validation and remote ancestry | timeout; cache key correctness | unknown until phase timings |
| CodeQL (rust) | P/M/D/S | ? | 458 (5) | manual build, not security analysis | retain manual build and analysis; profile | missed extraction if changed | 0–30 s setup estimate |
| CodeQL (actions) | P/M/D/S | ? | 43 (5) | distinct workflow scanning | retain | none | 0 |
| CodeQL upload | P/M/D/S | ? | 30 (5) | depends on both analyses | preserve upload permissions and SARIF categories | lost results | 0 |
| Gitleaks (full history) | P/M/D/S | G | 22 (5) | policy excludes duplicate Gitleaks | retain both history/ref scans | secret exposure | 0 |

18 distinct PR job contexts, 14 in CI plus 3 CodeQL and 1 Gitleaks. Other workflow checks are not PR-triggered: Contract surface, Privileged Linux provider validation (already disabled pending prepared runner), Scorecard analysis, Generate CycloneDX SBOM. A separate aggregate UI may appear; no evidence for a nineteenth job. Do not treat existing skips as passes.

Gate evidence: #533 merged at 23:20:19Z after [research cancellation](https://github.com/anderstvoss/virtualgamepad/actions/runs/47580681821/job/145864171188) at about 23:17Z; #534 merged 23:44:21Z after [research cancellation](https://github.com/anderstvoss/virtualgamepad/actions/runs/47582821992/job/145870973929) at about 23:41Z. This strongly suggests research is not a normal gate, or bypass was used. #455 explicitly reports macOS policy is not required, whereas historical Alpha 1 closeout listed it as required; verify current settings before any migration. No other failed-check counterexamples in sample prove the exact gating set. G classifications are provisional based on documented core lint/test/policy/security qualification, not inferred from success alone. Names and required status must be exported by Anders; no branch-protection query performed.

## Raw timing matrix

Seconds; C = cancelled. Column PR links below identify run triples in CI/CodeQL/Gitleaks order. Source: each Actions jobs endpoint, latest attempt. PR head SHA accessible from corresponding PR metadata.

| Check | #528 | #530 | #533 | #534 | #536 |
|---|---:|---:|---:|---:|---:|
| Rust lint | 74 | 81 | 69 | 63 | 77 |
| Cross Mac | 39 | 39 | 40 | 42 | 39 |
| Cross Windows | 41 | 38 | 40 | 35 | 37 |
| MSRV | 58 | 75 | 55 | 61 | 55 |
| Test Linux | 81 | 90 | 108 | 102 | 77 |
| Test Mac | 97 | 45 | 80 | 73 | 72 |
| Test Windows | 127 | 112 | 124 | 115 | 116 |
| Policy Linux | 40 | 48 | 42 | 42 | 51 |
| Policy Mac | 49 | 36 | 36 | 59 | 52 |
| Policy Windows | 65 | 68 | 71 | 76 | 60 |
| Supply chain | 213 | 262 | 223 | 242 | 199 |
| Dependency | 13 | 14 | 17 | 16 | 14 |
| Python | 43 | 44 | 40 | 44 | 38 |
| Research | 581 | 449 | 607 C | 616 C | 328 |
| CodeQL Rust | 471 | 388 | 489 | 479 | 464 |
| CodeQL Actions | 44 | 47 | 48 | 40 | 36 |
| CodeQL upload | 34 | 29 | 28 | 25 | 32 |
| Gitleaks | 23 | 16 | 22 | 28 | 19 |

| PR | CI | CodeQL | Gitleaks |
|---|---|---|---|
| #528 | [run](https://github.com/anderstvoss/virtualgamepad/actions/runs/47578311950) | [run](https://github.com/anderstvoss/virtualgamepad/actions/runs/47578311915) | [run](https://github.com/anderstvoss/virtualgamepad/actions/runs/47578312001) |
| #530 | [run](https://github.com/anderstvoss/virtualgamepad/actions/runs/47581891563) | [run](https://github.com/anderstvoss/virtualgamepad/actions/runs/47581891535) | [run](https://github.com/anderstvoss/virtualgamepad/actions/runs/47581891646) |
| #533 | [run](https://github.com/anderstvoss/virtualgamepad/actions/runs/47580681821) | [run](https://github.com/anderstvoss/virtualgamepad/actions/runs/47580681826) | [run](https://github.com/anderstvoss/virtualgamepad/actions/runs/47580681831) |
| #534 | [run](https://github.com/anderstvoss/virtualgamepad/actions/runs/47582821992) | [run](https://github.com/anderstvoss/virtualgamepad/actions/runs/47582822032) | [run](https://github.com/anderstvoss/virtualgamepad/actions/runs/47582822047) |
| #536 | [run](https://github.com/anderstvoss/virtualgamepad/actions/runs/47584032563) | [run](https://github.com/anderstvoss/virtualgamepad/actions/runs/47584032346) | [run](https://github.com/anderstvoss/virtualgamepad/actions/runs/47584032350) |

The five merged PRs span 22:54:31–23:54:21Z (59m50s); #531 also merged in that interval. This is not the full approximately two-hour wave reported by the owner. It excludes earlier head revisions, review delays and queues. On #536, CodeQL analysis itself was 404 s, its manual Rust build only 11 s; Rust lint Clippy 9 s and API check 6 s; Linux test build 8 s, tests 25 s; cargo-audit step 139 s. On #530 cargo-audit took 206 s. Research's single combined validation step took 322, 442, 572 s on #536/#530/#528; #529 it was cancelled after 604 s ([run](https://github.com/anderstvoss/virtualgamepad/actions/runs/47497577688/job/145604118801)). #529 changes acceptance TOML and docs, not gitlink or .gitmodules. The current evidence is timeout/cancellation, not a proven corpus defect; distinguish any earlier attempt failure from this conclusion.

## Duplication, paths, and ranking

Stable lint builds metadata for Clippy and rustdoc for two packages; Linux tests check and build/link/test the workspace; same source but different Cargo artifact types. CodeQL's manual build uses its own key and serves a separate analysis. MSRV is 1.85 while repository pin is 1.95.0 ([manifest](https://github.com/anderstvoss/virtualgamepad/blob/10560263f575f2b0838960ae200079110f395fce/Cargo.toml#L35-L39), [toolchain](https://github.com/anderstvoss/virtualgamepad/blob/10560263f575f2b0838960ae200079110f395fce/rust-toolchain.toml#L1-L15)); never share incompatible compiler outputs. Cross builds have per-target keys, and native jobs differ in platform/ABI. The Rust cache action is pinned, with default per-job identity; the same action does not make job filesystems shared. Explicit shared-key support is available in the pinned action [metadata](https://github.com/Swatinem/rust-cache/blob/d1527c8f67ef9af357290475d4af4b0fab8f12e0/action.yml#L5-L55) (external licence not verified; no source excerpts). Verify actual cache-hit/restore logs before changing keys, avoid parallel writers for identical cache keys, and keep toolchain/target/lockfile/build flags in identity. A combined stable Linux job may save one provisioning/setup (~15–40 runner seconds), but serialize checks and break context names unless carefully migrated. No recommendation to merge jobs before measurement.

CI trigger has no path filter. A docs-only PR or research pin-only PR still runs all 18 jobs (normal public PR), and the PR-only dependency review is still valuable. Gitleaks scans all refs; CodeQL scans Rust and Actions; policy checks all files; the API snapshot and workspace checks can have indirect inputs. Do not use workflow paths-ignore on required checks (pending checks may block) or job-level success stubs. No skipping even if path appears irrelevant. Use path classification only to label/profile runs, not suppress validation; a future content-addressed execution/reuse design would require explicit separate coverage approval, not proposed here.

Ranked by benefit under coverage constraint:
- **Critical-path research instrumentation / optimization**: 5.5–9.7 min successful baseline; unknown savings until per-phase split. Raise timeout to 20 min to stop spurious red/cancelled result; may increase worst-case runtime, not a speedup. Cache only downloads keyed by exact lock and pin, rerun every validator/test and remote ancestry check.
- **APT resilience**: avoid losing a complete 6–10 min critical-path attempt for transient failures. No savings on healthy runs. Bounded retries add at most 70 s sleeps plus network/request time.
- **Supply-chain and pre-commit caches**: 1–3 min runner time on cargo-audit, likely zero wall time if CodeQL/research still dominate. Pre-commit 10–25 s per OS estimated; no evidence of cache hits measured.
- **Concurrency/merge sequencing**: already configured for all three PR workflows. Do not change cancellation to cover main; history scanning and publication matter. Avoid speculative refreshes; if one obsolete full run is avoided, up to ~8 min critical-path compute, not guaranteed merge latency. Strict up-to-date setting remains owner's choice.
- **Job consolidation/splitting**: modest setup savings or faster diagnostics; current tests 25–38 s on sampled Linux runs, so splitting is not justified. Separate research step timings, not additional runners. Local cross checks save a full feedback cycle if catching a target-only failure; no CI runtime savings.

## Infrastructure incident #547

At snapshot, #547 is open, head fb987f405b0d4387dcfed4dfcaedd0a9b1e725e9. First-attempt failed audio provisioning jobs: [Linux test](https://github.com/anderstvoss/virtualgamepad/actions/runs/47595753486/job/145912223297), [MSRV](https://github.com/anderstvoss/virtualgamepad/actions/runs/47595753486/job/145912223351), [Rust CodeQL](https://github.com/anderstvoss/virtualgamepad/actions/runs/47595753467/job/145912223015). Logs confirm failed package indexes and exit 100 in all three; missing PipeWire development package confirmed in Linux test and [second MSRV attempt](https://github.com/anderstvoss/virtualgamepad/actions/runs/47595753486/job/145914034495). The other two second-attempt jobs were still in progress in the API snapshot; the owner's reported repeated failures are not independently verified for them. Do not conflate egress restriction, mirror unavailability and transport failure; the specific connection-refusal wording was not matched in retrieved logs. Check runner egress audit and Ubuntu service status if retries fail.

| Mitigation | Cost/risk | Decision |
|---|---|---|
| Retry entire signed update + install, strict update error handling | 3 tries; 10/20 or 10/20/40 s sleeps; bounded per-request timeout; genuine missing packages still fail | first |
| Cache .deb downloads or bake runner image | distro/arch/repository snapshot key, signature/checksum verification, image maintenance, CVE refresh, cache trust; no stale indexes or cached installed system tree | evaluate only if failures persist |
| Pinned signed mirror | allowlist change, availability/ownership review and ongoing maintenance; must preserve security pockets, signed metadata and HTTPS | fallback only; do not relax egress |

## Proposed changes (text only; Anders applies)

All following are insertion-style diffs or replacement sketches, not applied or tested. Existing code is referenced by line range rather than reproduced (AGPL). Preserve exact existing pinned actions and security permissions. No invented dependency revision.

### 1. Research timing and timeout

At CI lines 508–540 replace the research job timeout with 20 minutes, and split the existing combined shell block into separate steps, retaining the existing Dependabot condition on **every** new step. Keep the same runner, checkout, lock, venv, all current commands, and execution order. Step names are new; move existing commands without editing them. Keep remote verification live. This is a structural patch sketch:

```diff
@@ pinned research job: replace current timeout @@
+    timeout-minutes: 20
@@ replace combined validation step with named phases @@
+      - name: Prepare hash-locked research environment
+        # Move existing environment creation and locked installation here.
+      - name: Check publication safety
+        # Move existing publication guard here.
+      - name: Validate corpus schema and records
+        # Move existing validator here.
+      - name: Run corpus tests
+        # Move existing corpus unittest invocation here.
+      - name: Verify adopted revision and remote ancestry
+        # Move existing adoption check here.
+      - name: Run VG script tests with corpus present
+        # Move existing VG unittest invocation here.
```

The comments are edit instructions, not runnable steps; add the existing run commands and same condition to each. Do not increase concurrency or drop test phases. Time 5–10 comparable PRs and inspect largest phase before selecting an optimization. If pip download cost is material, add the already-pinned setup-python action with cache set to pip and cache-dependency-path set to protocol-research/requirements-dev.txt **after** checkout; verify cache identity includes the pinned lock content and Python version. Keep hash verification and installation on every run.

### 2. APT helper (recommended real change in a separate review; not made here)

At helper lines 24–27, replace the two apt invocations with an original wrapper. Use existing apt options and unchanged packages; pass package list as function arguments. Use strict index acquisition, retries and timeouts; retry install with full index refresh after any failure. No sudo/environment changes.

```diff
@@ replace final update/install calls with wrapper and call @@
+install_with_retry() {
+  local attempt
+  for attempt in 1 2 3; do
+    if apt-get "${apt_options[@]}" -o Acquire::Retries=1 \
+        -o Acquire::https::Timeout=20 -o APT::Update::Error-Mode=any update &&
+       DEBIAN_FRONTEND=noninteractive apt-get "${apt_options[@]}" \
+        -o Acquire::Retries=1 -o Acquire::https::Timeout=20 \
+        install -y --no-install-recommends "$@"; then
+      return 0
+    fi
+    if (( attempt < 3 )); then
+      printf 'APT attempt %s failed; retrying\n' "$attempt" >&2
+      sleep "$((10 * attempt))"
+    fi
+  done
+  return 100
+}
+# Call install_with_retry with the unchanged existing package arguments.
```

Actual wrapper sleep total 30 s; request time and per-source retries additional; timeout setting is per network operation, not a total deadline. Validate bash syntax and simulated transient/permanent errors with command stubs and then on the next hosted run. Keep failure exit nonzero, no fallback to stale lists or unauthorized mirrors. No code committed here because no local harness and current incident ongoing.

### 3. Supply chain cache (CI lines 406–420)

Insert cache after toolchain setup and before audit install. Use pinned rust-cache revision already used elsewhere. Preserve existing cargo-deny and audit commands unless validated that a cached binary reports exact pinned version; if not, reinstall locked version. Always execute audit against freshly updated advisory DB. Benchmark restore overhead and reject if no net benefit.

```diff
@@ insert before audit tool installation @@
+      - name: Cache pinned audit tool
+        uses: Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0
+        with:
+          key: supply-audit-0.22.2
+          cache-targets: "false"
+          cache-bin: "true"
```

Cache executable provenance: restrict cache producers to existing trusted workflow scope, do not load artifacts from untrusted external jobs, retain exact tool version and locked install on miss; inspect cache action behavior and ensure advisory freshness. The current cargo-install invocation may no-op on an exact cached install; verify experimentally. If security posture cannot be maintained, do not adopt. For policy, use a pinned actions/cache version already approved by owner (not supplied here) with path runner.temp/pre-commit-cache, key including OS, Python version, pre-commit config hash and hash-locked requirements. Do not cache policy outcomes. Avoid broad restore keys.

### 4. Stable Linux cache experiment (not default)

At the stable lint and Linux test cache steps, add a shared key only after separating target artifacts or proving the action's target cache semantics and single trusted writer; matrix non-Linux jobs retain existing keys. A/B compare cold and warm runs, including cache save/restore overhead, and retain existing check names. Do not share with MSRV or CodeQL.

```diff
@@ candidate stable Linux dependency cache inputs @@
+          shared-key: stable-linux-deps-v1
+          cache-targets: "false"
```

This trades existing target cache hits for registry/tool sharing and could regress performance. Do not apply unless evidence supports it. If consolidation ever follows, preserve every command and introduce a new context in parallel before owner changes protection; remove old contexts only after verifying the new one covers identical checks. No coverage change recommended.

### 5. Local cross-target command (proposed new script; not committed)

```diff
+++ scripts/check-cross-target-lint.sh
+#!/usr/bin/env bash
+set -euo pipefail
+cd "$(dirname "${BASH_SOURCE[0]}")/.."
+for target in aarch64-apple-darwin x86_64-pc-windows-msvc; do
+  rustup target add "$target"
+  cargo clippy --locked --workspace --all-targets --all-features \
+    --target "$target" -- -D warnings
+done
```

Run from Linux with the repo-pinned toolchain, rustup and Clippy component installed; optionally preinstall both targets once. Match CI's compile/lint-only scope; this is not native linking, runtime test or hardware validation. If local environment needs target-specific SDKs, report setup failure rather than suppressing the check.

### 6. Naming and trigger hygiene

No diff to concurrency: [CI](https://github.com/anderstvoss/virtualgamepad/blob/10560263f575f2b0838960ae200079110f395fce/.github/workflows/ci.yml#L12-L14), [CodeQL](https://github.com/anderstvoss/virtualgamepad/blob/10560263f575f2b0838960ae200079110f395fce/.github/workflows/codeql.yml#L17-L19), [Gitleaks](https://github.com/anderstvoss/virtualgamepad/blob/10560263f575f2b0838960ae200079110f395fce/.github/workflows/gitleaks-history.yml#L11-L13) already cancel superseded PR runs. Keep existing triggers, all matrix rows and fail-fast false. Do not path-filter. For tooling, use stable workflow + job display name and matrix labels; do not match job IDs to display names. Existing mixed vocabulary includes Rust lint vs Cross-target lint vs Rust build and test; Pinned protocol research is not the job ID; Gitleaks workflow/job repeat name; CodeQL upload is a separate dependent check. Proposed canonical future names are CI / Rust lint (Linux), CI / Cross lint (macOS ARM64), CI / Cross lint (Windows x64), CI / MSRV, CI / Rust test (OS), CI / Policy (OS), CI / Supply chain, CI / Dependency review, CI / Python tests, CI / Research pin; CodeQL / Rust, Actions, Upload; Gitleaks / Full history. These are naming concepts, not literal GitHub contexts. **Do not rename now**; exact context migration is owner-only and must avoid a protection gap.

## Scheduled / main-only jobs

Cron UTC. Last scheduled run per repository-level Actions schedule query; latest overall from push query where applicable. Actual schedule runs can be substantially delayed; compare scheduled nominal time to created_at, not a promise. Readership not established: artifact publication, code scanning, or public scorecard publication proves availability, not human review. Keep all security and test coverage.

| Workflow | Schedule / trigger | Last observed schedule | Last observed other run | Recommendation / readership |
|---|---|---|---|---|
| Provider Tier B | Mon 08:00 + dispatch | [Nov 30 20:53Z success](https://github.com/anderstvoss/virtualgamepad/actions/runs/46510865287) | latest manual not established | keep; contract tests plus worker validators distinct; existing privileged job disabled; owner assign reviewer |
| Scorecard | Mon 04:23 + main + protection-rule + dispatch | [Nov 30 15:44Z success](https://github.com/anderstvoss/virtualgamepad/actions/runs/46453861938) | [Dec 5 23:54Z push success](https://github.com/anderstvoss/virtualgamepad/actions/runs/47584892353) | keep; published score and SARIF, human reader unknown |
| CodeQL | Tue 06:41 + PR/main/dispatch | [Dec 2 03:31Z success](https://github.com/anderstvoss/virtualgamepad/actions/runs/46803125108) | [Dec 6 PR failure](https://github.com/anderstvoss/virtualgamepad/actions/runs/47596776864), [Dec 5 main success](https://github.com/anderstvoss/virtualgamepad/actions/runs/47584892242) | keep; security-extended and SARIF upload; reader unknown |
| Gitleaks | Mon 05:17 + PR/main/dispatch | [Nov 30 17:03Z success](https://github.com/anderstvoss/virtualgamepad/actions/runs/46468995665) | [Dec 6 PR success](https://github.com/anderstvoss/virtualgamepad/actions/runs/47596776825) | keep; full history and all refs, not replaceable by PR diff |
| SBOM | no schedule; main/dispatch | not applicable | [Dec 5 23:54Z push success](https://github.com/anderstvoss/virtualgamepad/actions/runs/47584892219) | keep per-main SHA, 90-day artifacts; verify release consumer and attach final SBOM through owner process |

Tier B contract checks include selected crate lib tests, production/USB audio probe and workspace command validation; existing disabled privileged runner is not a pass and not a proposal to disable anything. Do not infer anyone reads scheduled outputs from successful runs alone. Suggest owner weekly triage of failures/security alerts and release SBOM, no automated extra workflow needed.

## Anders to apply (priority)

1. Apply/test APT retry wrapper; preserve signature verification, exact package set and egress rules; if continued failure, inspect allowlisted endpoints and runner logs.
2. Split research timings, raise timeout, investigate bottleneck; maintain all research checks even on unchanged pin. Do not cache verification results. Check exact status of #529.
3. Cache pinned cargo-audit install and then policy/Python downloads only after trust/key review. A/B measure warm and cold runs.
4. Keep existing cancellation and triggers; limit speculative update-branch churn. Do not path-filter or change branch freshness requirements.
5. Add local cross-target script and document use; reconcile current required contexts manually, retain existing names until safe migration. Assess test splitting only under #538 if coverage is affected.

## Blocked / limitations

- Exact protection context list not accessible by design; status classifications provisional; bypass cannot be ruled out. No workflow or settings writes.
- Workflow-specific run-list endpoint rejected by connector; repository-level schedule and push lists worked. Latest Tier B manual run and any Scorecard rule-event run not established; dates above are observed, not asserted global maxima.
- Full prior-head timing and queue/wave replay not measured; #547 second-attempt Linux and CodeQL still incomplete at snapshot. No external service diagnosis or local execution.
- No proof of human scheduled-result readership, cache hits across jobs, or actual speedup from proposed patches. Estimates are hypotheses with baselines; research and CodeQL may continue to dominate wall time.
- No changes to test/security coverage; no local toolchain tests or new dependencies. This PR adds only this review.
