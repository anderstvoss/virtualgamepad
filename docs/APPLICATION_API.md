# Application API: reviewed ordinary-root alpha boundary

`virtualgamepad` is a standalone curated-controller appliance. The root API owns
virtual controllers, not physical discovery, normalization, routing, player slots,
host provisioning, application threads, or filesystem persistence.

```rust,no_run
use virtualgamepad::{create_dualsense, CreationOptions, RealizationId, DualSenseControl, DualSenseOptions};
# fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut controller = create_dualsense(
    CreationOptions::new(RealizationId::LINUX_UHID_USB),
    DualSenseOptions::default(),
)?;
let identity = controller.identity().map(|identity| identity.bytes());
controller.set_native(DualSenseControl::Cross, true)?;
controller.commit()?;
controller.service(&mut |output| { /* consume native output promptly */ })?;
controller.neutralize()?;
controller.commit()?;
controller.close();
if let Some(error) = controller.diagnostics().last_error() {
    eprintln!("cleanup: {error}");
}
# Ok(()) }
```

The example is a short lifecycle illustration. A live endpoint requires continuous
servicing. See [`controller_loop`](../examples/controller_loop.rs) for a bounded
application owner for the original four families.

## Realization levels and device access

Keep using the existing `RealizationId::LINUX_*` constants. The identifiers
are stable; the compiled curated registry provides typed presentation metadata.
A consumer with a `gr-curated-controllers` dependency can look up
`gr_curated_controllers::registry::FAMILIES` by `ControllerId`, then call
`FamilyEntry::realization_for(target)` to obtain the
`FamilyRealization` for that family and target. Its `tier` has
`label()` and `description()`; `mechanism()` identifies the Linux
device mechanism, and `permission.requirement()` describes host access.
`display_label()` combines the unchanged ID, level and permission.

| Realization ID | Level | Mechanism | Permission |
| --- | --- | --- | --- |
| `linux.uinput` | Generic | uinput | needs uinput access |
| `linux.uhid.usb` | Native HID | UHID | needs UHID access |
| `linux.uhid.bluetooth` | Native HID | UHID | needs UHID access |
| `linux.usbip.usb-audio` | Real USB | USB/IP-VHCI | needs root broker |
| `linux.dummy_hcd.usb-hid` | Real USB | dummy_hcd | needs root broker |

The reserved **Real radio** level has no realization. Neither a level label
nor a registry declaration establishes host acceptance, protocol fidelity or
physical radio capability; consult the [support matrix](CONTROLLER_SUPPORT.md).

## Selection and identity

Choose an exact realization with `CreationOptions::new(target)`. All seven
families offer `LINUX_UINPUT`. Wii Remote also offers `LINUX_UHID_BLUETOOTH`,
which uses Bluetooth bus metadata through local UHID. `DualSense`, `DualShock4`,
Switch Pro, Xbox 360 and Steam Controller 2026 also offer `LINUX_UHID_USB`.
Xbox Series selects `LINUX_UINPUT` or `LINUX_UHID_BLUETOOTH` with
`XboxSeriesOptions::default()`. Each realization has its own published restrictions
and acceptance status. Creation has no automatic fallback.

Use common `CreationOptions` for realization and audio and the matching
family options for controller-specific settings. Family options implement
`Default` and can be reused. Each creation gets fresh internal request and
session ownership. `association().creation()` is a process-local observation.

For Sony USB or Bluetooth UHID, and Switch Pro USB or Bluetooth UHID,
save the handle's typed `identity().bytes()` (unwrap the Sony option when present).
The optional USB/IP composite path has its own worker/identity constraints; do
not assume that a device-data override is supported there. Restore an identity
with the matching `Identity::from_bytes(bytes)?` and pass it to
`FamilyOptions::default().with_identity(identity)`. The root re-exports the
curated identity types, so generation and restoration return the same errors
at both layers. Sony uses pairing-feature byte order, and Switch Pro uses
display order. Both require locally administered unicast flags. Switch Pro
also retains the address on uinput, where the kernel provider has no unique-ID
setter. Wii Remote options restore a locally administered unicast address in
display order, and Steam Controller 2026 options restore a validated serial
via `SteamController2026Identity::from_serial`. Both handles expose their
resolved identity on either realization. Wired Xbox 360 uses options with no
persistent identity. Use distinct identities for simultaneously connected controllers. Storage belongs to the
application.

### Identities and Steam

For `DualSenseIdentity`, `DualShock4Identity` and `SwitchProIdentity`, choose
the identity method according to the intended lifetime:

- `generate()`: create a fresh random identity (the default creation policy).
- `derive(key)`: derive a deterministic identity from an application-scoped key.
- `from_bytes(bytes)`: validate and restore previously stored identity bytes.

Steam-facing applications should derive one stable identity per logical player
slot, then reuse it on subsequent connections. For example:

```rust
use virtualgamepad::{DualSenseIdentity, DualSenseOptions};
let options = DualSenseOptions::default()
    .with_identity(DualSenseIdentity::derive("com.example.app/player-1"));
```

Use distinct keys for simultaneously connected controllers of the same family.
vg does not arbitrate duplicate identities; host drivers may reject them or
consumers may conflate them. Derived identities are stable across vg versions,
but the finite identity space permits collisions. Creation still starts a fresh
protocol session.

Steam client build `1794536281` may fail to list a newly seen native-HID
controller during an affected launch ([#511](https://github.com/anderstvoss/virtualgamepad/issues/511)).
The very first connection of a derived identity can still be missed. Once Steam
has seen that identity in a successful connection, subsequent connections were
observed to list reliably across launches and USB/Bluetooth UHID presentations.
This is a workaround for the observed Steam bug, not an upstream fix.

For opt-in acceptance tests only, `VIRTUALGAMEPAD_INPUT_LAB=1` relabels
DualSense/DS4 UHID or uinput `phys` into the corresponding
`virtualgamepad/input-lab/{uhid,uinput}/` namespace.
Applications must not set this variable. See the
[optional input-lab setup](DEPLOYMENT_AND_VALIDATION.md#optional-sony-input-lab-isolation).

Association exposes `components()`, each with typed `kind()`, a display role,
optional input surface or audio endpoint metadata, and transport-specific requested
identity. Audio components do not populate requested HID identity fields. Consumers
must not assume a fixed count. Cached paths and selectors do not establish
continuing ownership. Internal Wii expansions remain package protocol state unless
independently represented as host components.

## State, exposure and servicing

Each family retains its own state, numeric units/ranges, native button enum,
motion/touch types and output vocabulary. Native and spatial button readback
describe accepted state, not host/SDL visibility. DS4 Cross and Switch B both map
to spatial South; selecting by label is an explicit application choice.

`DualSense` exposes caller-owned levels through `DualSenseInputs` and
`controller.inputs()`. Use `set_inputs(DualSenseInputs)` for replacement or
`edit_inputs` for a fallible grouped edit. Read battery and accepted motion clocks
through `controller.status()`. Battery updates use the handle setters, and
`refresh_motion()` explicitly advances and commits a motion sample.

Every family uses `inputs()` and a copyable `status()` read view. Xbox Series
status exposes only `target()`; no battery or input clock is invented for it.
See [ADR-0025](adr/ADR-0025-input-model.md) and the
[final migration table](ALPHA_API_MIGRATION.md#alpha1--alpha2-final-consumer-table).

Rejected edits preserve accepted state. Failed commits preserve retryable dirty
state where delivery remains retryable. `neutralize()` edits semantic input;
commit it to send. Neutralization does not erase identity, battery metadata,
protocol clocks or host-owned outputs. Commit does not promise one wire report.

Service on readiness **and** monotonic deadlines while input is unchanged.
Recompute readiness, write interest and `next_service_in()` after service/commit.
Zero means service now; `None` removes timer interest, not necessarily read
interest. Polling sessions require bounded polling. Readiness descriptors borrow
the controller; never close them or retain a raw descriptor after that borrow.

Required host requests complete internally before optional native observations.
Applications cannot reply to them. Native output retains Sony flags, LED changes, adaptive-trigger bytes and
unknown payloads, plus Switch encoded motor words and subcommand payloads.
Optional observations are bounded; loss is reported by
`dropped_output_events()`. Conventional force-feedback upload is not playback.
A typed `rumble()` accessor is available on the applicable output event types:
Switch Pro decoded HD-rumble intent, DS4, Xbox 360, Xbox Series and Wii Remote.
The original native event and raw bytes remain accessible. The Xbox 360
`decode_xusb` helper is **source-only**; standard-HID UHID does not accept XUSB
output reports. Switch Pro decoding does not establish physical motor response.
See [typed haptic records](RUMBLE_RECORDS.md).

TODO(alpha2-final): VG-2 journal family wiring and acceptance.

Close is terminal and idempotent. Diagnostics remain available after closure,
including cleanup failures and both loss counters. `diagnostics().dropped_writes()`
counts malformed, unacknowledged host writes discarded by the provider without
failing the session. `diagnostics().dropped_output_events()` counts optional
application observations lost from the bounded output queue. Create a new controller
for another session. Host OPEN/CLOSE observations are distinct from library session
lifetime.

## Input transactions and error handling

For every family, `inputs()` borrows the last accepted native input snapshot.
`set_inputs(controller.inputs().clone())` validates a **complete** candidate;
`edit_inputs(|candidate| { /* edit native controls */ Ok(()) })` groups edits
and validates only the final candidate. Targeted setters use the same
transaction semantics. An accepted edit is not delivered until `commit()`.
For a held button, use `neutralize()` and `commit()` before closing if the
consumer needs to observe the release. Motion refresh methods are
family-specific and must not be used simply to retry backpressure.

Creation returns `ControllerError` for unsupported selections, missing host
prerequisites or failed setup. Input operations return `ControlError` for
validation or closed-session failures; transport delivery can be retryable or
terminal as indicated by the error. A rejected edit preserves accepted inputs
and pending work, and close is idempotent. Inspect `diagnostics().last_error()`
after close for cleanup failure rather than treating `close()` as proof of
host-node removal. `host_outputs()` returns the latest retained snapshot,
not a continuous stream; an unimplemented retained-state query is a typed
unavailability rather than an empty output event.

## Migration from the pre-108 surface

| Before | Preliminary application API |
| --- | --- |
| `CreationOptions { target, session }` | `CreationOptions::new(target)`; keep lab/correlation IDs in the application |
| `RealizationTarget::{Evdev,Uhid,DummyHcd}` | Explicit `RealizationId::LINUX_*` constants; ambiguous associated aliases removed |
| `poll_output(...)` | `service(...)`, including idle protocol work |
| `ProviderError` / `ProviderDiagnostics` | `ControllerError` / read-only `ControllerDiagnostics` |
| `provider_diagnostics()` | `diagnostics()` and accessors |
| Single association fields and `role()` | `association().components()` with component accessors |
| `gr_hid::Readiness` on handles | Borrowed `ServiceReadiness` |
| Raw provider events and manual GET/SET replies | Controller-native observations; replies are internal |
| Switch `refresh_motion()` | Continue servicing advertised deadlines; do not synthesize protocol cadence in the application |

## Experimental boundary and compatibility

The `experimental` feature exposes the former broad root surface under
`virtualgamepad::experimental`. Supporting workspace crates remain unstable SPI,
not an arbitrary controller/provider plugin contract. The `test-support` feature
of the curated crate supplies fake-provider construction only for workspace tests;
ordinary builds do not enable it.

Each ordinary family handle now exposes `host_outputs()` under owner D2
(#176 comments 6325147128 and 6328169640). It returns a typed snapshot
(`DualSenseOutputState`, `DualShock4OutputState`, `SwitchProOutputState`,
`Xbox360OutputState`, `WiiRemoteOutputs`, `SteamController2026Outputs`, or
`XboxSeriesOutputState`) of accepted host output values and a revision,
independently of the bounded observation queue, including after close. The
revision advances once per accepted value change; repeated identical values and
malformed requests do not advance it. Read the snapshot for latest levels and
use events for edges and diagnostics. These values do not prove physical delivery.
The same views remain available through the experimental curated handles.
The standard-HID Xbox 360 presentation exposes an empty snapshot at revision
zero on UHID and USB/IP. The `evdev_rumble` field on the original four retained
state types is populated only by uinput. USB/IP workers refresh the snapshot
during `service()` and capture the final values on orderly close. If a worker
fails, `host_outputs()` returns the last validated snapshot and controller
diagnostics record the failure. USB/IP creation requires an installed worker
with retained-output operation v1.

Ordinary-root `surface().restrictions()` lists the retained-host-outputs
restriction on `dummy_hcd`.

Under owner decision D5 (#176 comment 6325079527), `dummy_hcd` stays in the tree
as experimental and not recommended because it needs root and host provisioning.
Controller buildout targets near feature-complete UHID realizations; `dummy_hcd`
and USB/IP remain optional faithful tiers, never default paths. Gadget creation
is rejected by normal root constructors with its Gate G reason.
Research implementations/tests remain available; no supported function was
silently mapped to a lower-fidelity realization. USB gadget, Bluetooth and audio
support are not promoted by API cleanup. The demo disables gadget selection and
uses the same application API as ordinary consumers.

The ordinary root signatures are checked against the reviewed alpha snapshot.
The holistic release review and remediation retain unresolved acceptance gates;
a signature freeze alone does not establish readiness. The intended alpha is
Git-based; registry publication remains disabled. Changes after alpha require rationale and
migration notes, not a promise of 1.0 compatibility.


## Audio and read-only metadata

Selected surfaces expose `output_kinds()` alongside the existing `outputs()`
event-code descriptors. Native kinds describe rumble motor roles, mono/RGB LEDs,
player indicators and adaptive triggers. uinput exposes conventional rumble only;
Xbox UHID has no output kinds. The compiled registry carries family-native kinds
(Xbox uses its evdev rumble kind). Display, speaker and impulse-trigger vocabulary
is available but undeclared by the current families; no capability is implied by
an enum variant alone. Existing restriction reasons still apply.

`InputTopology::typed_inputs()` describes pressure buttons, binary capacitive
contact, signed relative 2D displacement, bounded point sets and load cells.
Descriptors retain native ranges and load-cell units; controller-native state
and operations own values. The original four families leave this slice empty.
Future controller packages can declare these kinds without hiding them in custom
modules. New kind and retained-state types are non-exhaustive; consumers must
allow future variants/fields. `InputTopologyError` is also non-exhaustive;
downstream matches must include a wildcard arm to handle future validation errors.
The reviewed D2 update added retained outputs, descriptor accessors and a
typed-input validation error.

Topology descriptors are read-only semantic metadata, not external controller
construction or GUI sizing policy. Inspect their accessor slices and native ranges;
controller-native state remains authoritative.

Audio is disabled by default. `AudioOptions::new(AudioExposure::Emulated)` explicitly
requests functional audio. Playback/microphone ownership each applies to all groups
in that direction. UHID may own associated caller-session `PipeWire` endpoints;
USB/IP is a distinct opt-in WIP composite realization. Both reject unsupported
feature/platform/topology combinations without fallback.

Borrow audio briefly with `controller.audio()`. PCM processing runs on owned workers;
`service()` handles controller protocol/output work and discovers propagated audio
failure. Readiness and write interest describe the controller provider, not PCM
queue availability. Audio health participates in deadlines without promising a
fixed polling cadence. Recompute readiness/write interest/deadlines after service
or commit; callbacks and PCM batches should remain bounded.

A requested audio component is required. Audio or HID failure closes the logical
creation when discovered; close is terminal and idempotent. Neutralization does
not flush audio. Endpoint selectors invalidate on close/recreation; retained
association/diagnostic snapshots neither keep endpoints alive nor prove ownership.

Use `AudioDiagnostics` for retained health and loss, typed errors for sample
alignment/ownership/closure, and optional `microphone_consumed_frames()` for
pacing. `playback_accounting()` and `microphone_accounting()` return optional
`AudioDirectionAccounting` for the active direction, including generation,
produced/consumed frame counters and explicit loss telemetry. Missing direction
means `None`, not zero loss. Graph timing is experimental instrumentation, not
measured end-to-end latency.
See [audio](CONTROLLER_AUDIO.md) and [migration](ALPHA_API_MIGRATION.md).

## Lifecycle observations and companion topology

Host Start/Open/Close/Stop observations arrive through the same bounded output
path as controller feedback after required protocol handling in `service`. Their
order is preserved; diagnostics account for observation overflow. Closing an
application controller does not invent a host lifecycle event. Subscription close
disconnects publication, drains accepted events and waits for finite callbacks;
a callback can close its own subscription without joining itself. A panicking
callback terminates that subscription and increments its panic diagnostics.

DS4 uinput creation owns a gamepad node and a separate touch companion. The
primary component surface describes the complete logical controller; the touch
component exposes its association role and creation-scoped identity. Applications
should iterate topology components rather than assume one input component per
controller. Touch requires an isolated consumer for safe acceptance testing.

The supporting `gr_hid::Protocol::lifecycle` hook now returns `Option<Output>`;
custom implementations must return their observation or `None` after state
handling. Supporting `ControllerAssociation` constructors also need the new
`companions` field. These SPI changes leave ordinary root signatures unchanged.

The supporting curated and ordinary-root handles expose retained host outputs.
Optional observation callbacks remain bounded and lossy. The internal retained view survives event eviction and terminal close.
For USB/IP, the installed retained-output-v1 worker transmits validated
snapshots through the existing worker contract: `host_outputs()` reflects
in-service updates and the terminal FINAL snapshot after orderly close.
The host run for #350 checked those three broker/worker behaviors on its
pinned candidate, not a general streamed event or physical-output guarantee.

## Wii attachment and EEPROM, and Steam scheduling

Use `create_wii_remote(creation, WiiRemoteOptions::default())` with the
selected target. `inputs()` borrows `WiiRemoteInputs`; `status()` returns copyable
`WiiRemoteStatus` with revision, `MotionPlus` presence, battery and topology
generation. Native extension and `MotionPlus` samples use `WiiNunchukInputs`,
`WiiClassicInputs` and `WiiMotionPlusInputs`. Detached input values carry levels;
creation options select revision and live `attach` selects attachment presence.
`set_inputs` and `edit_inputs` reject extension kind changes and non-neutral
`MotionPlus` samples while absent. After attaching an extension, clear levels
with `wii.neutralize()`, or clone `wii.inputs()`, call `.neutralize()` on that
snapshot, then pass it to `set_inputs`. `WiiRemoteInputs::default()` describes no
extension and is rejected while an extension is attached. Use
`wii.current_topology()` for live topology. The input value's `projected_input_topology`
helper is only for detached editor projections with explicit attachment context. Battery is
owned by the protocol, read through `battery()` or `status().battery()`, and
remains readable after close. `attach` applies the attachment and `MotionPlus` presence in
one transaction. Re-read `current_topology()`, `topology_generation()` and
`association().components()` after an accepted change. The Bluetooth-bus UHID
realization owns an addressed EEPROM image. Supply it through
`WiiRemoteOptions::with_eeprom_image` and check `resource_dirty()` before or
after closing. Resolve the terminal resource with
`resolve_resource(WiiResourceDisposition::KeepSnapshot)` or `Discard`.
Persist a kept image in the application. Uinput lacks the addressed memory
channel and reports the resource unavailable. See
[ADR-0013](adr/ADR-0013-persistent-resources.md) and
[ADR-0019](adr/ADR-0019-live-topology.md).

```rust,no_run
use virtualgamepad::{
    create_wii_remote, CreationOptions, RealizationId, WiiExtension,
    WiiRemoteOptions, WiiResourceDisposition,
};
# fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut wii = create_wii_remote(
    CreationOptions::new(RealizationId::LINUX_UHID_BLUETOOTH),
    WiiRemoteOptions::default(),
)?;
wii.attach(WiiExtension::None, true)?;
let topology = wii.current_topology();
wii.service(&mut |event| { /* consume optional native observations */ })?;
wii.close();
let snapshot = wii.resolve_resource(WiiResourceDisposition::KeepSnapshot)?;
# Ok(()) }
```

```rust,no_run
use virtualgamepad::{
    create_steam_controller_2026, CreationOptions, RealizationId,
    SteamController2026Options,
};
# fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut steam = create_steam_controller_2026(
    CreationOptions::new(RealizationId::LINUX_UHID_USB),
    SteamController2026Options::default(),
)?;
steam.service(&mut |event| { /* consume optional native observations */ })?;
let readiness = steam.readiness();
let watch_write = steam.wants_write();
let service_in = steam.next_service_in();
let latest = steam.host_outputs()?;
# Ok(()) }
```

Use the same readiness and deadline loop for Wii and Steam. Steam compatibility
options retain their curated defaults. The opt-in PCM observation payload and
retained last-packet view follow the existing curated behavior described in
[ADR-0023](adr/ADR-0023-controller-subsystems.md).

## Xbox Series

```rust,no_run
use virtualgamepad::{
    create_xbox_series, CreationOptions, RealizationId, XboxSeriesButton,
    XboxSeriesOptions,
};
# fn main() -> Result<(), Box<dyn std::error::Error>> {
let mut series = create_xbox_series(
    CreationOptions::new(RealizationId::LINUX_UINPUT),
    XboxSeriesOptions::default(),
)?;
series.set_button(XboxSeriesButton::Share, true)?;
series.commit()?;
series.service(&mut |event| { /* consume conventional force feedback */ })?;
let latest = series.host_outputs()?;
series.close();
# Ok(()) }
```

`XboxSeriesInputs` uses signed xpad evdev coordinates with positive Y down.
Trigger positions are 10-bit. `set_triggers` on the inputs validates both
values. Share and Guide are independent. `XboxSeriesOutputEvent` carries
conventional force feedback on uinput and native HID output on Bluetooth-bus
UHID. `host_outputs()` retains the latest two-motor evdev playback or
four-channel Bluetooth command, including trigger amplitudes and timing bytes.
The selected surface lists the realization's limitations.

`DualShock4Controller::inputs()` borrows native `DualShock4Inputs` levels.
`status()` returns copyable `DualShock4Status` battery metadata and accepted
motion/contact clock positions. Input replacement and edits cannot replace that
status; `refresh_motion()` keeps its separate explicit clock-advance semantics.

`SwitchProController::inputs()` borrows `SwitchProInputs`; `status()` returns
copyable `SwitchProStatus` with the accepted motion timer and live host-selected
stream state. The accepted timer is separate from the existing
`motion_report_counter()` transport observation. Input edits preserve stream
state, and `refresh_motion()` keeps its existing explicit delivery behavior.

`Xbox360Controller::inputs()` borrows native `Xbox360Inputs` levels.
`status().battery()` reads separate controller-owned metadata, retained after
close. Battery setters remain explicit handle operations; input replacement,
edits and neutralization preserve that metadata.

`SteamController2026Controller::inputs()` borrows native
`SteamController2026Inputs`, including the caller's motion source timestamp.
`status()` returns copyable `SteamController2026Status` with the wired protocol's
next report sequence, configured compatibility/stream/desktop modes and accepted
host mapping/lizard/IMU settings. Unknown or unavailable observations are `None`;
reduced uinput has no HID protocol or feature channel. The status view remains
readable after close, and input edits cannot replace protocol metadata.

`XboxSeriesController::inputs()` borrows `XboxSeriesInputs` for uinput or Bluetooth
UHID. `status().target()` reads the selected realization, including after close.
Battery telemetry and caller-visible input clocks are not modeled for this
family; host rumble remains separate through `host_outputs()`.
