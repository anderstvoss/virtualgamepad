# Alpha 2 periodic stress suites

Baseline `7d6ba2ac49a7020718269c3be4b7e7a4338a3549`. The suites below are proposals. Times are elapsed budgets for warmed builds, with separate setup and artifact time. Measure the first three runs before revising the budgets. No hardware was exercised in this audit.

## Inventory and reuse

- The [coverage map](coverage-map.md) lists all 78 ignored Rust cases. Two provider smoke tests run in `.github/workflows/provider-tier-b.yml:99–100`. Keep their exact filters. The two P10 placeholders and the private feedback child make an unrestricted ignored run unsuitable.
- `tests/root_uhid_live.rs:8,42` exercises sibling service, identity restoration and cleanup. `tests/root_audio_live.rs:8,58` adds bounded audio and HID threads. Extend these only for prepared hosts. The integration test at `crates/gr-curated-controllers/tests/evdev_feedback_live.rs:328,422` already isolates the feedback consumer and verifies sibling removal.
- `tests/uhid_close_latency.rs:16–55,169` measures ten UHID family/transport pairs, three startup states and close versus drop. The default is ten repetitions per cell. Extend its owned-device checks and duration summaries. Keep the raw device inventory private.
- The #166/#372 oracle at `xtask/src/neutral_oracle.rs:412` rejects foreign identities and keeps the first decoded report. `xtask/src/lib.rs:123` creates concurrent instances of one family, samples each stage and closes twice. `xtask/src/linux.rs:888,997` implements the Linux backend. Reuse its sample schema for mixed families and feed actual observations into the oracle. The oracle alone is a deterministic evaluator.
- `crates/gr-usbip/src/control/property_tests.rs:149,359,490` and `crates/gr-curated-controllers/src/dualsense.rs:3119` provide four proptest blocks. Preserve their short cases in ordinary CI and add separate seeded long cases.
- `crates/gr-audio-linux/tests/pipewire_live.rs:316,419,434,444,999–1069` provides three 60-second trials per family, independent graph control, duplex and close/recreate checks. `scripts/run-pipewire-audio-lab.py` and `scripts/validate-broker-audio-live.py` supply isolated graphs and marker checks. Run the direct control before product trials.
- `scripts/alpha1-host-run.sh`, `scripts/alpha2-polish-report.py`, `scripts/run-sdl3-gamepad-probe.sh` and `scripts/steam-e2e/harness.py:1057` already cover ownership, resumable receipts and consumer selection. Use the existing Steam tester’s neutral baseline and stop mechanism. Keep its desktop samples outside CI artifacts.

## Workloads

Use a fixed seed plus a recorded replay seed. Run one suite per process, derive the expected event stream from the workload before servicing it, and stop admitting new work on failure. Always drain or cancel pending work and check every acquired resource. Record family, transport, seed, scale, operation counts, maximum queue depth, latency percentiles and cleanup verdicts. Count accepted, rejected, retried, dropped and cancelled operations separately. Each input or command has an expected terminal disposition.

| Suite | Tier | Default | Gate | Estimated minutes, default / gate |
| --- | --- | --- | --- | --- |
| ST-1 | ci-scheduled | 8 per family, 500 rounds | 32 per family, 2,000 rounds | 2 / 8 |
| ST-2 | ci-scheduled | 2,000 lifecycles | 20,000 lifecycles | 2 / 10 |
| ST-3 | ci-scheduled | 60 simulated seconds per target | 600 simulated seconds | 3 / 12 |
| ST-4 | ci-scheduled | 10,000 cases per codec | 100,000 cases | 4 / 18 |
| ST-5 | ci-scheduled | 1 million frames per layout | 10 million frames | 2 / 8 |
| ST-6 | ci-scheduled | 20 batches of 100 sessions | 100 batches of 200 | 2 / 9 |
| ST-7 | arm64-vm | 1 and 4 per family, 5 cycles | 1, 4 and 8 per family, 20 cycles | 10 / 35 |
| ST-8 | kalux | 10 repetitions per close cell | 50 repetitions per cell | 15 / 60 |
| ST-9 | kalux | One mapped sweep per target | Three sweeps per target, cold and warm | 30 / 120 |
| ST-10 | kalux | Three 60-second trials per selected path | Three 300-second trials per selected path | 30 / 150 |

### ST-1 — Mixed controller pool

Model a game server with seven families active together. Extend `crates/gr-curated-controllers/src/common/session_tests.rs:237,613,1362` and `crates/gr-hid/src/tests.rs:394`. Cycle through supported HID and evdev presentations. Assign repeated application IDs but distinct creation ownership, then interleave edits, reverse requests, idle polls and one removal per round. Exercise optional Wii attachments and Steam desktop mode only when explicitly enabled.

Use the registry to enumerate valid pairs. Reject undeclared pairs before provider calls. Assert every sibling progresses within the scheduled round, neutral input comes from the intended instance, and no report, effect, cursor or callback crosses the session boundary. Check exact cleanup counts and zero pending work after application shutdown. Compare concurrent creation samples with `xtask/src/lib.rs:123`.

### ST-2 — Churn and interrupted delivery

Simulate clients reconnecting while the host probes. Drive `crates/gr-hid/src/lib.rs:230,403,420,552`, `crates/gr-curated-controllers/src/common/session.rs:561,648,808`, `crates/gr-provider-linux-uhid/src/lib.rs:115,387` and `crates/gr-provider-linux-uinput/src/lib.rs:31,252`. Rotate the family, failing component and cut point through creation, START, GET, SET, input submission, optional callback, STOP, close and drop. Include failed opens, short writes, uncertain completions, a blocked reply and a close during a partial USB/IP transfer.

The default HID budget is 32 input slots, 16 submissions per service and a 100,000-microsecond reply deadline. Run both default and minimum supported budgets. A consumed request gets one exact completion or a terminal failure. A retry retains the original bytes and ID until accepted or cancelled. Never consume a second request while a required reply is blocked. Check no late output after close, reverse-order resource cleanup, and sibling progress. Exercise `crates/gr-usbip/src/worker/completion_queue.rs:37,59` with partial writes and an absolute deadline.

### ST-3 — Sustained reports and reverse floods

Run a virtual clock. Drive DualSense Bluetooth at 1,000 reports per simulated second and USB at 250 using `crates/gr-curated-controllers/src/dualsense/protocol.rs:129,158`. Drive DualShock 4 at 250 on both buses using `dualshock4.rs:1184` and `common/snapshot.rs:131`. Switch Pro uses 250 after full-mode selection at `switch_pro/protocol.rs:235,261`. These are implementation schedules.

For Xbox 360 and Xbox Series use the edit-driven snapshot paths in `xbox360.rs:798` and `xbox_series/definition.rs:437`. Sweep 125, 250 and 1,000 caller edits per simulated second. Use those same offered loads for Wii at `wii_remote/codec.rs:577,629` and Steam at `steam_controller_2026/codec.rs:521,551`. Wii has no measured fixed cadence. Steam schedules desktop repeats and stream deadlines separately. For each evdev family count accepted commits and full emitted snapshots.

Offer bursts of 1, 16 and 64 reverse events, alternating GET, SET, unacknowledged output and force-feedback requests. Include rumble, LED, trigger and haptic updates and invalid packets. Check service ordering, exact acknowledgements per report class, retained values, bounded optional loss and replay gaps. Verify count conservation at each burst boundary. Compare final state with an independent serial oracle. Record simulated rate, actual wall throughput and p50/p95/p99 service latency separately.

### ST-4 — Boundaries and wrap

Extend USB/IP properties at `crates/gr-usbip/src/control.rs:30` and `control/property_tests.rs:149,359,490`. Feed each declared HID report class through `crates/gr-hid/src/lib.rs:33,516` and each family’s request handler. Generate empty, truncated, exact, one-past and oversized bodies, invalid numbering and direction, duplicate request IDs, inconsistent declared lengths, wrong checksums, unknown modes and boundary axes and triggers. Include GET and SET at 4,096 and 4,097 bytes. Keep small explicit cases for every boundary alongside the generator.

Start counters just below their limits. Check sequence and sensor timestamp wrap, Switch timer rollover, Wii alternating reports, Steam packet order and checksum recalculation across rollover. Check saturating deadlines and terminal journal sequence exhaustion independently. Mutate one field at a time with a known-good packet as the reference. Assert exact error, unchanged accepted state, bounded queue and no residual host request. Save the seed and minimized synthetic input only.

### ST-5 — Audio and haptic continuity

Simulate a sustained duplex application with stalls and partial reads. Use `crates/gr-audio-contract/src/queue.rs:78,169,193,223,253,302`, `crates/gr-usbip/src/worker.rs:306,329,429`, `crates/gr-curated-controllers/src/steam_controller_2026/streaming.rs:224,278,316,367` and `wii_remote/codec/speaker_decode.rs:135,278` for the existing decoder fixture. Exercise the compiled channel layouts, 1/127/128/129/512-frame blocks and repeated queue wrap. Alternate producer flush, consumer flush, underrun, restart and close during a write. Use synthetic indexed samples with distinct channels.

Assert accepted prefix and retry suffix, channel order, exact discontinuity positions, separate intentional silence and loss counters, and no replay after restart. Compare Steam feedback deadlines and packet acceptance with journal entries, and Wii decoder state across reconfiguration. Validate the consumer’s distinct marker count so equal totals cannot hide loss.

### ST-6 — Resource hygiene

Run the churn and flood workloads in a dedicated process. Warm up before collecting a baseline, then record batch-end resources after close and join. Use `crates/gr-hid/src/group.rs:171,208`, `crates/gr-curated-controllers/src/common/host_output_journal.rs:201,276,356,368`, `crates/gr-audio-worker/src/client_pcm.rs:225,232` and `demo/src/gui/service.rs:249,260`. Hold a slow reader, fill the journal and force eviction, run diagnostics continuously and close with pending work.

Assert exact owned descriptor and thread counts return to baseline, all worker joins finish, queue and journal capacities stay fixed, and retained payload bytes, diagnostics and replay batches respect configured limits. Track live allocation count and bytes in an isolated test executable using a test-only counting allocator around the system allocator. Require no outstanding per-session allocations after teardown. Report RSS and allocator high-water separately, since allocator caches may retain pages. On Linux count descriptors and tasks from process-local inventories with the sampling handles closed between measurements.

### ST-7 — Live scale and portability

Run the root live harness and `xtask/src/linux.rs:578,888,997` on the arm64 VM. Start with neutral single devices, then vary concurrency and mix supported families only after the isolated setup can hold the pool. Reuse the existing feedback probe for exact nodes. Test reverse traffic and removal in first, middle and last positions. Check initial neutral, independent progress, correct ownership, repeated close and no orphaned nodes. Save raw timing for diagnosis only. An unavailable driver or insufficient capacity produces an explicit blocked cell.

### ST-8 — Probe teardown under load

Extend the close harness using `crates/gr-curated-controllers/src/common/uhid_drain.rs:34,93,121`, `switch_pro/probe_drain.rs:48,52` and `wii_remote/lifecycle_tests.rs:1170,1272,1314`. Add an active output arm and a request arriving near the quiet boundary. Measure drain and destroy separately, compare immediate close, idle close, serviced close and drop, and verify the exact owned nodes disappear after each trial.

Check the two-second service bound and record the count of closes at or above one second. A kernel destroy overrun is a separate finding. Flag the known Wii tail with a trace of command timing, driver state and cleanup. Require zero unaccounted requests or leaked nodes. Never convert a missing observation into a fast success.

### ST-9 — Consumer mapping and contention

Use `xtask/src/linux.rs:761,1282,1336,1403`, `scripts/steam-e2e/harness.py:1057` and the SDL mapping runner at `crates/gr-curated-controllers/tests/dualsense_uhid_live/mapping.rs:163`. Exercise each eligible family in an isolated consumer, then repeat with Steam active. Separate local Bluetooth-bus UHID from real radio observations. Include the stable-identity opt-in and random-default arms, Steam listing refresh, Xbox trigger sweeps, Wii extension changes, and Sony press/release and contact mapping. Compare actual backend, exact owner, activated controls, release, reverse effects and cleanup. Record missing controls and competing clients explicitly. A dirty baseline must send no stimulus.

### ST-10 — Native audio soak

Run the independent graph before each workload on kalux. Use `crates/gr-audio-linux/tests/pipewire_live/graph_latency.rs:151,235,386`, `crates/gr-audio-linux/src/pipewire_backend.rs:699`, and `scripts/validate-broker-audio-live.py:461,970`. Compare Samples and NativeClient ownership under idle and controlled load, including 128/256/512-frame graph quanta. Exercise all twelve USB duplex ownership cells at the gate. Run three trials per selected profile and keep the graph and USB matrices in separate jobs if they exceed the time budget.

Require exact marker production and consumption, consistent direction-specific loss accounting, no duplicated frames, clean worker shutdown and restored routing. Record latency distributions against the existing local trial checks. Failed controls block attribution to the library. Keep known loss visible in the report and require explicit disposition before promotion.

## Gating and layout

Use `#[ignore = "stress: ST-1"]` and the corresponding suite ID for each new case. Name all hosted tests `stress_ci_` plus a descriptive suffix. Put public seams in the owning crate’s `tests/stress_*.rs` and private protocol fixtures in adjacent `src/**/stress_tests.rs` modules. Keep isolated live tests in distinct `stress_vm_` and `stress_kalux_` targets. Use a separate integration binary for the allocator and process resource counts.

A Cargo feature would be selected by the existing `--all-features` command. Ignored tests compile there but only run through an explicit filtered invocation. A proposed `scripts/run-stress.py` accepts exactly one tier and `VG_STRESS_SCALE=default|gate`. Reject unknown values. Enumerate the expected test names for each tier, fail on missing or empty selections, and run only those names with `--ignored --exact --test-threads=1`. Existing live tests need an explicit allowlist. Never use an unfiltered ignored run.

Use the following commands after implementation. Set the scale to `gate` for checkpoints and release candidates.

```sh
VG_STRESS_SCALE=default python3 scripts/run-stress.py ci-scheduled
VG_STRESS_SCALE=default python3 scripts/run-stress.py arm64-vm
VG_STRESS_SCALE=default python3 scripts/run-stress.py kalux
```

Use a separate subprocess per suite with a bounded deadline and a report even on failure. The hosted runner never opens host device nodes. Local execution requires an explicit manifest of eligible targets, a prepared isolation environment and an operator-selected destination for private traces. Abort the next cell if cleanup fails. The public summary contains only allowlisted numeric counters, categorical outcomes, test names, seeds and revision. Preserve the first failure and append cleanup outcomes. Run the same seed again for reproduction.

## Proposed workflow

Text for owner review. The pins and allowed endpoints follow the baseline `.github/workflows/ci.yml` and `.github/workflows/sbom.yml`. The job runs only in-process tests. The timeout allows 65 minutes for gate workloads plus build and upload.

```yaml
name: Periodic stress
on:
  schedule:
    - cron: '17 3 * * 0'
  workflow_dispatch:
    inputs:
      scale:
        description: Workload size
        type: choice
        options: [default, gate]
        default: default
permissions:
  contents: read
concurrency:
  group: stress-${{ github.ref }}
  cancel-in-progress: false
jobs:
  stress:
    if: ${{ !github.event.repository.private }}
    runs-on: ubuntu-latest
    timeout-minutes: 100
    steps:
      - name: Harden runner
        uses: step-security/harden-runner@aebdcf6156ab6691adf63218240e476564a1ed4c
        with:
          egress-policy: block
          allowed-endpoints: >
            archive.ubuntu.com:443
            security.ubuntu.com:443
            api.github.com:443
            github.com:443
            codeload.github.com:443
            objects.githubusercontent.com:443
            raw.githubusercontent.com:443
            uploads.github.com:443
            static.rust-lang.org:443
            static.crates.io:443
            index.crates.io:443
            crates.io:443
            *.actions.githubusercontent.com:443
            *.blob.core.windows.net:443
      - name: Checkout
        uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1
        with:
          persist-credentials: false
      - name: Install Linux audio build dependencies
        run: sudo bash scripts/install-ci-audio-deps.sh
      - name: Install Rust
        uses: dtolnay/rust-toolchain@683b588c487a69d01f6c6ddf40f036ff682cc2c8
        with:
          toolchain: stable
          components: rustfmt, clippy
      - name: Cache cargo
        uses: Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0
      - name: Run in-process suites
        timeout-minutes: 75
        env:
          VG_STRESS_SCALE: ${{ inputs.scale || 'default' }}
        run: python3 scripts/run-stress.py ci-scheduled
      - name: Upload stress report
        if: always()
        uses: actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9
        with:
          name: stress-${{ github.run_id }}-${{ github.run_attempt }}
          path: target/stress/summary.json
          if-no-files-found: error
          retention-days: 14
```

## Gate checklist

| Gate | Hosted | arm64 VM prompt | kalux prompt |
| --- | --- | --- | --- |
| Ordinary PR | Compile ignored cases in the normal workspace checks | None | None |
| Weekly | ST-1–6 default | None | None |
| Checkpoint merge | Dispatch ST-1–6 gate on the candidate SHA | ST-7 gate with ordinary-user UHID/uinput and owned-node cleanup | ST-8 gate and ST-9/10 default for affected families and audio paths |
| Release candidate | ST-1–6 gate on the frozen SHA, archive sanitized report | ST-7 gate, record blocked cells and exact cleanup | ST-8–10 gate with isolated Steam, Bluetooth reference hardware and independent audio controls |
| Targeted rerun | Replay the failing seed and its nearest boundary cases | Repeat the affected device and a sibling control | Repeat the same driver, client, graph and workload, preserving the first failure |

For the VM prompt, confirm the candidate revision, available device nodes, isolated ownership and cleanup baseline. For kalux, record the selected client, driver, graph and competing consumers before starting. Require a separate verdict for each missing or blocked cell. Compare results only under equivalent conditions.

## Implementation packages

| Package | Scope | Tier | Estimated changed lines |
| --- | --- | --- | --- |
| TA-S1 | Runner, scale validation, exact suite inventory, public summary and empty-selection regression | CI | 400–650 |
| TA-S2 | ST-1 mixed-family fixture, round-robin service and per-owner oracle | CI | 450–750 |
| TA-S3 | ST-2 fault injection, partial delivery and cleanup counting | CI | 500–800 |
| TA-S4 | ST-3 virtual cadence, host floods and per-family disposition checks | CI | 600–900 |
| TA-S5 | ST-4 HID report generators, serialization and wrap cases | CI | 500–850 |
| TA-S6 | ST-4 USB/IP sequences, property replay and boundary checks | CI | 350–600 |
| TA-S7 | ST-5 PCM queue and USB/IP accounting workload | CI | 450–750 |
| TA-S8 | ST-5 Steam and Wii stream state and feedback checks | CI | 400–700 |
| TA-S9 | ST-6 process resource counters and bounded journal soak | CI | 450–800 |
| TA-S10 | ST-7 mixed live pool and creation oracle adapter | Local, arm64 VM | 500–850 |
| TA-S11 | ST-8 close harness extensions and probe phase receipts | Local, kalux | 350–650 |
| TA-S12 | ST-9 consumer sweep and Steam tester integration | Local, kalux | 500–850 |
| TA-S13 | ST-10 graph controls, marker trials and USB matrix | Local, kalux | 550–900 |

Land the runner first. Keep workflow activation in an owner-reviewed change after the hosted suite names and report schema settle. No new dependencies are proposed. Use the workspace proptest dependency, standard library and existing Python harnesses.
