# Alpha 2 regression packages

Test baseline `7d6ba2ac49a7020718269c3be4b7e7a4338a3549`. Estimates include fixture edits and review space. Each package fits within about 1,000 changed lines. All eight packages run without root or hardware.

## Scheduling

The cleanup audit’s file ranges describe an older layout. At the fetched main revision, CL-A1 through A8 and A10 through A15 and CL-B1 through B24 have landed. CL-A9 is the remaining allocation proposal. It touches the audio routing path in the demo. The packages below target the post-extraction paths and can start now. [reviews/alpha2-code-cleanup-audit.md](https://github.com/anderstvoss/virtualgamepad/blob/7d6ba2ac49a7020718269c3be4b7e7a4338a3549/reviews/alpha2-code-cleanup-audit.md).

Open PR #541 changes the ignore and hook inputs. Coordinate fixture expectations with that draft. #555 changes workflow action pins and #565 changes the test matrix. Match history triggers by event and scope, independent of those changes. #564 adjusts the MSRV and mechanically edits Rust sources, including Sony data and the close harness. Recheck affected contexts before applying a package. #529 changes acceptance manifests and #539 changes the Steam tester. Neither is a prerequisite for the CI packages.

## TA-R1 — Sony feature overrides

**Now** · CI · 350–650 lines. L-vg3-031.

Extend `crates/gr-curated-controllers/tests/device_data.rs` and the fake HID fixture in `crates/gr-curated-controllers/src/common/session_tests.rs`. Replace the two stale P10 placeholders. Use distinct synthetic feature values for two instances of each Sony family. Exercise USB GET for both families and DualSense Bluetooth GET, including the recomputed checksum. Assert exact normalized reply bytes, successful completion, independent defaults and unchanged readback after close. Assert typed refusal for DualShock 4 Bluetooth and explicit USB/IP overrides before opening. Reject wrong lengths and IDs before opening. For Switch Pro, reuse the existing supplied-image tests and assert the fake host sees the same values after a rejected write. CL-B4 and B23 have landed. Coordinate with #564 on the feature helpers.

## TA-R2 — DualSense motor validity

**Now** · CI · 150–300 lines. L-vg3-084.

Extend `crates/gr-curated-controllers/src/common/session/retained_tests.rs` with its existing HID rig and output helper. Establish a nonzero accepted pair, submit unflagged zero values, then a flagged stop. Compare decoded callbacks, retained motors and journal entries after each poll. Test both Bluetooth header forms and USB, repeat an idle poll, then close twice. The unflagged packet may carry other valid updates. Pin the current retention rule unless the owner decides to change stop semantics. CL-B2 and B5 have landed.

## TA-R3 — Creation oracle binding

**Now** · CI · 120–240 lines. L-vg1-107.

Extend `xtask/src/neutral_oracle.rs` with the existing owned-device prefix helper. Remove the device identity from discovery, keep a valid open and neutral report, and verify the final verdict against the missing-binding rule. Repeat with a conflicting device, a foreign creation and a legitimate unbound SDL marker. Separate missing identity from an undecodable packet followed by a valid first decoded report. Resolve the outcome-priority ambiguity with the owner before pinning the expected verdict.

## TA-R4 — Repository policy and history

**Now** · CI · 420–750 lines. L-vg1-001, L-vg1-010, L-vg1-002, L-vg1-003, L-vg1-004.

Add `scripts/tests/test_policy_hooks.py` and `scripts/tests/test_history_scan.py`. Use temporary Git repositories, synthetic paths, generated matcher inputs and stub executables. Assert that parent directory names do not poison ordinary filenames, the loopback rule fires, only the example environment file is allowed, hook definitions are exempt from their own path patterns, and each storage URI variant is detected. Check runner handoff, argument forwarding, ordering and failure propagation. Build a side branch and a tag with distinct commits and verify scan scope and workflow triggers. Coordinate with #541 and #555.

## TA-R5 — Executed probe identity

**Now** · CI · 180–350 lines. L-vg1-083.

Extend `scripts/tests/test_broker_audio_live.py` around the existing sealed-image fixture and mocked launcher. Bind the observed image to the selected digest and verify the same descriptor reaches execution. Reject a substituted observer or mismatched receipt even with a successful exit. Assert bounded cleanup on rejection and reconcile the requested scenario and ledger with the executed image. The current source-image test verifies the input digest. The new case should exercise the handoff and receipt separately.

## TA-R6 — Wii metadata and audio display

**Now** · CI · 180–320 lines. L-vg3-036, L-vg3-035.

In `crates/gr-curated-controllers/src/wii_remote/realizations.rs`, extend the native capability fixture across every role and both revisions. Assert bus and version independently of product ID. In `demo/src/gui/audio_lab.rs`, feed different playback, capture, loss and discontinuity values through the existing headless frame fixture. Assert visible label/value pairs before and after a busy frame. CL-A6 and B9 have landed. CL-A9 targets channel routing rather than the diagnostic draw path.

## TA-R7 — Journal monitor and API surface

**Now** · CI · 180–320 lines. L-vg3-074, L-vg2-058.

Extend the fake provider in `examples/host_output_monitor.rs` to force an overwritten prefix, then drain one record per read. Check the exact gap, cursor advance, terminal high-water mark and no replay on a second drain. In `scripts/tests/test_alpha_api_snapshot.py`, insert a synthetic public FamilySpec re-export in the supporting rustdoc fixture. Require a failing snapshot comparison even when the ordinary root is unchanged.

## TA-R8 — Ignore rules

**Now** · CI · 80–160 lines. L-vg1-011, L-vg2-001.

Extend `scripts/tests/test_private_device_data.py` with a disposable checkout and `git check-ignore`. Assert agent scratch, harness output and nested Python bytecode are ignored while ordinary package source remains visible. Include a tracked sentinel so broad exclusions cannot hide it. Coordinate with #541.

## Local candidates

Use the arm64 VM for timing-independent behavior and portability. Use kalux for hardware, Steam, Bluetooth, kernel-specific probes and timing. Each row below is a candidate, including cases with existing live checks. The environment must be prepared and isolated before device creation.

| Host | Ledger IDs | Area | Required observation |
| --- | --- | --- | --- |
| arm64-vm | L-vg1-028 | uinput feedback | A real evdev client must receive completed feedback transactions on owned nodes. |
| arm64-vm | L-vg1-085 | DualSense evdev | The host must classify the gamepad separately and the consumer must discover the associated touch node. |
| arm64-vm | L-vg1-087 | Xbox 360 SDL | South press and release must reach the intended SDL button without a phantom North press. |
| arm64-vm | L-vg1-089 | DualSense UHID | The kernel must complete startup and remove the owned device on close. |
| arm64-vm | L-vg1-090 | DualShock 4 UHID | Three live sessions with repeated application IDs must stay independent. |
| arm64-vm | L-vg2-070 | Host setup | Boot setup must leave the ordinary user able to create and remove owned uinput nodes. |
| arm64-vm | L-vg2-099 | Xbox Series SDL | The owned uinput path must produce correct mapped controls with HIDAPI disabled. |
| kalux | L-r-B-023 | Steam Controller UHID | Verify the intended controller’s consumer path on an isolated host. |
| kalux | L-r-B-052 | Consumer acceptance | Keep generic and stock driver runs distinct and verify restoration before the next session. |
| kalux | L-r-B-054 | PipeWire audio | Repeat sample and NativeClient continuity measurements with controlled load and separate verdicts. |
| kalux | L-vg1-052 | PipeWire audio | Measure duplex continuity and latency with native clients on an isolated graph. |
| kalux | L-vg1-061 | DualSense audio | Physical microphone sensitivity and routing need a level comparison with a real controller. |
| kalux | L-vg1-075 | Audio timing | Native Linux latency qualification needs a native clock and isolated graph. |
| kalux | L-vg1-076 | Controller fidelity | Compare the original four families against physical controls, feedback and motion on the same consumer. |
| kalux | L-vg1-077 | USB audio | Each ownership cell must deliver every measured marker without loss, replay, corruption or silence. |
| kalux | L-vg1-079 | Sony Steam | A clean Steam session must discover each owned Sony target and report the actual backend before allowing a mapping pass. |
| kalux | L-vg1-080 | PipeWire audio | Independent graph controls must sustain exact production and capture before attributing intermittent loss to the product. |
| kalux | L-vg1-105 | Provider timing | Hosted device creation is a smoke check and reliable latency needs a controlled local host. |
| kalux | L-vg2-034 | Wii Remote timing | Single and concurrent creations require separate measured startup and cleanup receipts. |
| kalux | L-vg2-038, L-vg3-073 | Wii Remote kernel | The owned Bluetooth-bus device needs observable binding, extension nodes and feedback. |
| kalux | L-vg2-042, L-r-B-010 | Wii Remote SDL | A fixed extension selected before opening can hold the claim while hotplug can lose it without reacquisition. |
| kalux | L-vg2-043, L-r-B-011 | Wii Remote gyro | Kernel motion events and SDL gyro delivery need independent verdicts even for the same input sequence. |
| kalux | L-vg2-045 | Wii Remote consumers | Native emulator and kernel results must be checked independently for each selected extension and compatibility mode. |
| kalux | L-vg2-054 | Wii Remote Dolphin | Compare fresh and previously activated devices separately for both Plus identity modes and each downstream accessory. |
| kalux | L-vg2-062 | Switch Pro SPI | Physical color and stick values require an independent retail comparison before claiming equivalence. |
| kalux | L-vg2-063 | Switch Pro timing | Measure sustained USB cadence on a physical controller before assigning a fixed report-period budget. |
| kalux | L-vg2-068 | DualShock 4 HID | A second-generation controller and an adapter require independent physical probe evidence. |
| kalux | L-vg2-077 | Steam Controller SDL | A partial button mask or missing touch verdict cannot qualify the full wired mapping. |
| kalux | L-vg2-078, L-r-B-034 | Steam Controller kernel | Verify decoded inputs on owned wired nodes separately from Steam client acceptance. |
| kalux | L-vg2-081 | Steam Controller SDL | The probe must observe the initial press after startup rather than miss the first button. |
| kalux | L-vg3-021, L-vg3-070 | Steam detection | Native HID listings must be checked on a clean Steam session with an independent discovery control. |
| kalux | L-vg3-037, L-r-B-050 | USB/IP consumers | Qualify stock and generic bindings separately and record the actual SDL and Steam paths. |
| kalux | L-vg3-044 | PipeWire audio | Native playback under load must expose marker loss independently of nominal throughput. |
| kalux | L-vg3-069 | DualShock 4 physical | Compare first-generation USB and Bluetooth identity behavior using a real controller. |
| kalux | L-vg3-071 | Wii Remote SDL | Check gyro delivery after MotionPlus mode selection independently of the kernel path. |
| kalux | L-vg3-075 | SDL haptics | Compare requested rumble with the typed accepted journal record and verify teardown per realization. |
| kalux | L-vg3-076 | PipeWire audio | Under load, count missing sample blocks separately from NativeClient continuity. |
| kalux | L-vg3-080 | UHID teardown | Measure close and drop separately through startup and teardown, including rare Wii stalls after the quiet window. |
| kalux | L-vg3-085 | Wii Remote Plus SDL | Record the actual SDL mapping and compare the owned evdev controls against the expected remote layout. |
| kalux | L-vg3-086 | Xbox Series Steam | Repeat full trigger sweeps on Bluetooth with xpadneo and compare the same sequence through evdev. |
