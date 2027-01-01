# Changelog

All notable changes to this project are documented here. The format is
based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and
this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Alpha 2 (in progress)

- **Fixed:** Switch Pro and Wii Remote UHID close continues servicing a
  provisional HID driver probe, so teardown can answer the Nintendo driver's
  startup requests. This removes the multi-second Switch Pro close stalls; rare
  Wii Remote stalls of several seconds remain (#532).
- **Added:** Ignored live UHID close-latency harness (`tests/uhid_close_latency.rs`,
  `VG_CLOSE_LATENCY_RUNS`) and the [close-latency audit](reviews/uhid-close-latency-audit.md)
  with a drain checklist for new families. `close()` docs state its blocking
  behavior.
- **Added:** Stable, key-derived identities for DualSense, DualShock 4 and Switch
  Pro as an opt-in Steam listing workaround (#511); random defaults unchanged.
- **Added:** Three local Bluetooth-bus UHID realizations (DualSense, DualShock 4,
  Switch Pro). These provide native HID over UHID, **not** Bluetooth pairing
  or a radio transport. Wii Remote and Xbox Series also expose their previously
  declared Bluetooth-bus UHID targets.
- **Added:** Caller-supplied identity and device data for the applicable
  families, with synthetic per-instance defaults; Sony calibration/firmware
  and Switch Pro SPI resource options are documented in
  [device data](docs/DEVICE_DATA.md).
- **Added:** Typed rumble/haptic output records for the implemented families,
  reviewed per-family host-output snapshots, audio diagnostics and optional
  USB/IP controller audio. See [haptics](docs/RUMBLE_RECORDS.md) and
  [audio](docs/CONTROLLER_AUDIO.md) for current acceptance limits.
- **Changed:** Registry realization level labels are now **Generic**,
  **Native HID** and **Real USB**, with a reserved **Real radio** level.
  Realization IDs are unchanged; curated `RealizationTier` variants changed
  ([migration notes](docs/ALPHA_API_MIGRATION.md)).
- **Changed:** All seven ordinary-root families use native
  `<Family>Inputs` views, transactional `set_inputs`/`edit_inputs`,
  targeted setters and separate controller status.
- **Pending:** VG-2 journal family wiring, Wii speaker validation, final
  audio/haptics and consumer runs, and final support promotion are tracked
  under [#365](https://github.com/anderstvoss/virtualgamepad/issues/365).
  These are not claimed as shipped.

### Added

- Proposed ADR-0026 broker service and client protocol (vgsp), covering the
  Alpha 2 integration and compatibility gate without implementation changes.
- `scripts/feature-matrix.py` lists or runs clippy for every feature cell
  (workspace defaults and all features, plus each package with no defaults,
  each feature alone and all features), which CI's all-features lint misses.
- `ControllerDiagnostics::dropped_writes()` exposes the provider's count of
  discarded malformed host writes, including after close.
- The ordinary root now includes Wii Remote and Steam Controller 2026 handles
  with typed input, retained outputs and service scheduling. Wii Remote exposes
  attachment topology and explicit EEPROM resolution.

### Changed

- Root and curated controller constructors take common realization options
  plus family options. The family options restore Sony and Switch Pro identity
  through `with_identity`. See the [alpha migration guide](docs/ALPHA_API_MIGRATION.md).

- Switch Pro UHID uses its per-instance address as the requested uniq in place
  of the old generic label. The curated API can restore that address while
  creating a fresh physical path.
- Steam Controller 2026 wired UHID enables its recorded Steam client profile by
  default, retaining the creation toggle and synthetic identity. PCM streaming
  remains opt-in. Document the valid-pose requirement for Steam gyro and give
  the demo a synthetic stationary pose while preserving API raw-zero defaults.
- Pin merged research #106 and cite its physical MIDI/PCM records. Keep wired
  Steam acceptance at wip until discovery is isolated or accepted by the owner.


- CI: harden-runner now uses `audit` instead of `block` on the macOS and
  Windows legs of the multi-OS jobs. Its pre-step ignores the step-level `if`,
  and on Windows block mode dropped OCSP/CRL and early DNS lookups (#260).
  Linux jobs stay in `block`.
- CI: bump `step-security/harden-runner` to v2.22.3, which fixes block mode
  dropping allowed connections on GitHub-hosted Linux runners (the cause of
  stuck CodeQL and secret-scan jobs, #260). Egress policy stays `block`.
- Documentation reorganized after Alpha 1: decision records moved to `docs/adr/`,
  the API snapshot and inventory to `docs/api/`, and Alpha 1 planning, gate and
  evidence records to `docs/history/alpha-1/`. Added `docs/STATUS.md` and a
  user-facing README.
- The public `controller-protocol-research` repository replaces the private
  protocol corpus. It is pinned by the `protocol-research/` submodule, marked
  `update = none` so Cargo and recursive clones skip it; `protocol-corpus.rev`
  and the corpus deploy key are no longer used. Checked-in fixtures moved to
  `tests/fixtures/protocol-research/` with identical bytes.

## [0.1.0-alpha.1] - 2026-10-14

- Git-only pre-release on `ae9e87b`. The Git
  tag `0.1.0-alpha.1` carries crate version `0.1.0` (`publish = false`). Consumers
  should pin by tag or full SHA; no crates.io publication is planned.
- Reviewed 110-item ordinary-root API for DualSense, DualShock 4, Switch Pro and
  standard-HID Xbox 360 on Linux uinput/UHID; Xbox is not proprietary XInput.
  Experimental exports and supporting crates remain outside the alpha contract.
- PR #149 lands lifecycle, callback, Sony touch-companion, Xbox identity and demo
  keyboard/routing corrections. Unsupported dummy_hcd creation rejects before
  resource allocation. Library default features remain empty.
- Seven scoped broker security/recovery phases passed (#115 closed). Opt-in
  USB/IP audio remains WIP: functional playback/microphone flow was observed,
  while strict zero-loss assertions failed and full routing remains deferred
  (#143/#145).
- Sustained audio continuity and latency are not validated in alpha; occasional audio dropouts may occur.
- Broader GUI review (#126), physical fidelity (#136), controller matching (#116)
  and native timing (#135) remain deferred. No screen-reader support is provided.
  Steam is deferred to x86-64 #144, confirmed by the release owner.
- The private protocol corpus is pinned by `protocol-corpus.rev` instead of a Git
  submodule, so Git consumers of the tag need no access to the corpus.
- See [release notes](docs/ALPHA_RELEASE_NOTES.md) and
  [current dispositions](docs/history/alpha-1/ALPHA_REMEDIATION_STATUS.md).

### Security

- Enforce `// SAFETY:` comments on every `unsafe` block
  (`clippy::undocumented_unsafe_blocks = "deny"`).
- Lint Python helpers with ruff (pyflakes + bandit rules) and run their
  unit tests in CI.
- Extend CodeQL to scan GitHub Actions workflows.
- Add harden-runner egress blocking to the full-history gitleaks workflow.
- Require a full-history secret scan before changing repository
  visibility; document Actions token, fork-approval and tag-protection
  settings.
