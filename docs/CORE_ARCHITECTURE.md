# Controller protocol and realization architecture

`virtualgamepad` is a standalone library for compiled, curated controllers. It does not own slot assignment, routing policy, runtime profiles, physical discovery, or automatic provider fallback. Each family may support caller-selected validated identity and device-data options; those are not arbitrary descriptor injection.

## Exact primary realization IDs

Applications select an exact primary controller realization. Typed creation options
explicitly request associated required components; association metadata describes
the resulting component set. See [ADR-0017](adr/ADR-0017-primary-realization-and-audio-components.md).

| ID | Mechanism | Implemented meaning |
| --- | --- | --- |
| `linux.uinput` | Generic · Linux uinput | Controller-owned evdev controls and supported outputs. |
| `linux.uhid.usb` | Native HID · Linux UHID with USB bus metadata | Local HID protocol presentation; not an actual USB device. |
| `linux.uhid.bluetooth` | Native HID · Linux UHID with Bluetooth bus metadata | Local HID presentation; no radio, BlueZ or pairing. |
| `linux.dummy_hcd.usb-hid` | Real USB · dummy_hcd and ConfigFS | Declared for four families but refused: f_hid lacks complete request metadata and negative replies. |
| `linux.usbip.usb-audio` | Real USB · stock Linux USB/IP/VHCI | Opt-in WIP composite HID/UAC2 for Sony and Xbox 360; uses the currently installed root broker, not a general application service facade. |

`RealizationId` is an extensible compiled string identifier. `RealizationTarget` and its `Evdev`, `Uhid`, and `DummyHcd` constants remain supporting-crate SPI aliases. `RealizationTargetSet::new(&[...])` declares a static membership set without a closed global enum. Unknown or mismatched paths fail preparation; they do not select another provider. Mechanism potential is not evidence of implemented or tested support.

## Compiled family registry and broker allowlist

The existing families are declared in one compile-time list in
`gr-controller-wire`; its immutable metadata can be consumed below the
broker/provider dependency boundary. The typed curated `FAMILIES` registry
attaches each definition's manifest, topology and target surfaces, including
intended realization tier and permission class. New test-only families can use
the same curated orchestration without editing production dispatch arms.

The typed registry also declares target-scoped subsystems, persistent resources,
refused operations and creation toggles. Each toggle has a stable family-local
name, a default, affected realizations and a fidelity note. Consumer-compatibility
shims default on. Features with side effects or an explicit opt-in policy default
off. The demo uses this metadata for its Wii and Steam advanced controls.

All seven ordinary-root constructors use `create_<family>(CreationOptions,
<Family>Options)`, with `CreationOptions::new(realization)`; the internal session
token is not a caller-created field. Family-specific builder options resolve
validated per-instance identity and supported device data while keeping caller
storage separate from the transport session. Future
realizations can consume additional identity fields, and resource or option
builders can grow alongside the registry. A receiver entry can declare the
families it hosts and the features of its own realization.

USB/IP profiles take a compiled `UsbProfileSpec`; semantic channel layouts,
report numbering, descriptors and strings remain controller metadata. Broker
and worker audio dispatch is generated from the same family list. The broker
accepts only its compiled IDs/tags; descriptor injection and arbitrary worker
executables are not interfaces. See [ADR-0018](adr/ADR-0018-compiled-broker-allowlist.md)
for the boundary and rejected transport-only alternative.

No ordinary-root API item, broker wire format or existing descriptor byte is
changed by this registry. Tiers are intended mechanisms, not validation results.
The shared UHID transport supports Bluetooth bus metadata, with curated fake-I/O
coverage on bus 5. Real Bluetooth radio and pairing support are separate.

## Ownership and data flow

```text
controller-native semantic state
    -> controller-owned stateful USB personality
    -> gr-hid runtime and logical HID commands
    -> Linux UHID transport and kernel envelopes
    -> host driver / application
```

DualSense, DualShock 4, Switch Pro, and the standard-HID Xbox 360 presentation use this path for UHID. Personalities own feature values, output acceptance, report sequences, timestamps, cadence, and handshake state. Shared snapshot helpers contain mechanics, with controller-supplied encoders and output validators. They do not select controller families.

The UHID provider handles CREATE2, INPUT2, output, GET/SET requests and replies, lifecycle notifications, readiness, and destruction. It contains no feature-response tables or controller-family branches. Required GET/SET processing is synchronous and independent of user callbacks. SET success follows personality validation. Unknown, malformed, and unsupported requests receive explicit errors or terminal cleanup if completion cannot be delivered safely.

Input/output/feature classes remain distinct. Logical payloads exclude a numbered report ID; serialization includes it once. Unnumbered reports use no logical ID. START flags are the runtime authority for numbering. STOP, START, consumer OPEN/CLOSE, and terminal library close have distinct meanings. Each request receives a session-scoped ordinal independently of a reusable kernel transaction ID.

The uinput path retains transactional evdev encoding. Curated controller sessions own conventional force-feedback acceptance, 64 stored effects, bounded completion retries and typed playback observations; uinput only decodes native ABI fields and executes replies. Applications no longer acknowledge curated upload/erase callbacks. See [ADR-0006](adr/ADR-0006-conventional-feedback.md). The earlier compiled dummy_hcd startup prototype remains in deterministic tests, but every construction entrypoint now rejects its incomplete request contract. Gate G preparation cannot enable that transport. The USB report encoders remain shared; a second mutable broker personality must not be introduced.

## State, scheduling, and delivery

Semantic edits clone and validate a candidate. Rejection preserves both accepted state and dirty status. HID timing belongs to the personality; changing motion state is not required to advance idle reports. DualSense and DS4 use the existing 4 ms compatibility cadence; Switch streams after its host handshake. These policies do not establish new physical timing evidence.

The runtime accepts an entire generated batch into a bounded queue before advancing protocol generation state. A definitely-unsent action retains its exact bytes. Partial success never replays earlier submissions; uncertain delivery terminates the session. Submission does not prove consumer observation or atomic visibility across components.

Each service call consumes at most one host event and makes a bounded number of submissions. Required replies have a reserved slot and a bounded retry deadline. Input receives service even under sustained requests. Optional output observations have separate bounded storage and an explicit loss counter; they cannot block required replies. Observations remain recoverable after a subsequent service error.

Call `service` (`poll_output` is excluded from the root application API) on controller readiness and at `next_service_in()`, even when input is unchanged. `commit()` also services HID work and preserves retryable accepted input when submission is blocked. `readiness()` exposes a borrowed descriptor where available. The caller owns the event loop and must stop using the descriptor after close. The demo continues to poll at its bounded USB cadence.

`close()` is terminal. Cleanup is attempted once, including failure; later edits and submissions fail. A host STOP cancels unsent input for that stopped presentation while preserving desired semantic state for START. Consumer CLOSE/OPEN is not terminal library close. Switch stream status and counters are read from the controller handle, not its semantic state snapshot.

## Feature parity, compounds, and audio

Each controller owns typed controls, numeric units, evdev presentation, outputs, and realization limitations. Motion, touch, LEDs, adaptive triggers, battery, and long-lived force-feedback objects must not silently disappear behind a generic gamepad model. Unsupported mappings must include a technical reason and regression coverage. Xbox's USB/HID presentation is explicitly not proprietary XInput/xpad emulation.

Existing compound helpers preserve preflight, reverse-order rollback, per-component identity, and cleanup regressions. Every selected component is required: terminal provider errors close the group, while `WouldBlock` permits explicit bounded retry. Cleanup errors remain diagnostic; host removal is not inferred from a failed close. Their older full-frame retry interface is not the new HID delivery contract; compound migration and advertised multi-UHID usefulness remain separately gated. Multiple UHID devices are not a composite USB device.

HID audio controls alone do not create PCM endpoints. Opt-in emulated audio is implemented as associated caller-session PipeWire endpoints or explicit composite USB/IP HID/UAC2. Requested audio is a required component; terminal failure closes the logical controller when discovered. Servicing HID does not pump PCM. Gate I defines naming; F/H retain live/consumer qualification limits. Matching and Bluetooth remain unavailable. See the [audio guide](CONTROLLER_AUDIO.md).

## Evidence and development

The independent public protocol research repository ([controller-protocol-research](https://github.com/anderstvoss/controller-protocol-research)) is pinned by the `protocol-research/` submodule, marked `update = none` so Cargo and recursive clones skip it; it is checked out explicitly only for research validation. Records distinguish source support, synthetic fixtures, compatibility policy, physical observations, and conflicts. Checked-in test artifacts carry revision and input hashes. Ordinary Cargo builds require no research checkout, credentials, or network access to that repository.

Private fake-I/O seams and the deterministic protocol harness cover request sequences, exact replies, framing, delivery failures, lifecycle, and cleanup. Kernel, physical, SDL, Steam, audio, and Bluetooth acceptance are separate axes. See the [gate ledger](history/alpha-1/GATE_STATUS.md), [deployment guide](DEPLOYMENT_AND_VALIDATION.md), and [supported-host procedure](SDL_ACCEPTANCE.md) for current limitations and reproducible validation.

Descriptor-based callers must watch readability and add writability while `wants_write()` is true, as well as servicing `next_service_in()`. This retries a blocked required reply before its terminal deadline. Polling callers may continue regular bounded service.

Current evdev consumer validation exposed a presentation boundary: DS4's combined
gamepad/touch node is not recognized as a gamepad by tested udev/SDL. A
controller-owned compound gamepad/touch presentation must be validated before
that acceptance gap closes. The provider must not classify, drop or reroute
controller controls implicitly. Native button codes and mapping revisions remain
controller-owned; Xbox's legacy assignment differs from Sony/Nintendo. See
[EXP-0011](history/alpha-1/experiments/EXP-0011-evdev-sdl.md).

The demo runs one service worker per controller, including Xbox and evdev.
Workers poll required output while the UI is idle, honor earlier protocol service
deadlines and maintain a separate 4 ms motion cadence. The UI consumes at most
200 retained log messages per controller and the latest indicator snapshot; a
busy display lock drops optional display updates instead of blocking servicing.
Worker stop or service failure closes the controller before waiting for another
UI frame. Each worker exclusively owns its live controller. The GUI edits a
native-state snapshot and submits at most one batch of 64 native commands through
a one-slot channel. It waits for the corresponding applied snapshot before
accepting another batch, preserving press/release order. No GUI drawing or display
lock holds the live controller. Rejection or failed submission closes the affected
session visibly; a rejected batch is never committed. Stop takes priority over
queued input at the next worker cycle. Removal joins the closed owner.
This is not a hard realtime guarantee: OS scheduling and provider I/O still matter.
Repaint timing is purely a display concern. Physical reference availability and
best-effort family scope are recorded in the
[validation policy](PHYSICAL_VALIDATION_POLICY.md).

### Service ownership and optional observers

All four curated handles expose `service(callback)` for required protocol work
and typed observations. Recompute readiness, write interest and the relative
monotonic deadline after service or commit. Zero duration means immediate work;
no deadline does not remove descriptor read interest. Closed native sessions now
advertise neither readiness nor deadlines, matching terminal HID sessions.

Curated evdev completes its bounded consumed request batch before invoking
optional observers, matching HID's separation. Up to 32 observations survive;
eviction increments `dropped_output_events`. A slow callback still delays the
next cycle, so callbacks must copy bounded data and return promptly. The public
`ControllerDiagnostics::dropped_writes()` counter tracks an earlier stage,
where the provider discards malformed, unacknowledged host writes without failing
the session. Both counters remain available after close. The library
starts no executor. A single owner can service multiple controllers; editing,
encoding and callback execution must not contain unbounded application work.
The demo uses the explicit service API with worker-exclusive controller ownership
and bounded native edit batches. These application-level workers are not a library
requirement. No hard realtime guarantee follows from this integration.

### Explicit emulated identity versus transport identity

Sony USB/UHID callers may opt into controller-typed identity restoration using
`DualSenseOptions::with_identity` or `DualShock4Options::with_identity`. The supplied
pairing bytes and controller-defined UHID `uniq` remain stable; the physical-path
instance suffix, personality, semantic state, timers and request queues are new.
Existing creation functions retain their fresh policy. Providers do not interpret
identity, storage remains caller-owned, and unsupported restoration targets fail
before open. This is the deterministic contract in
[ADR-0008](adr/ADR-0008-explicit-sony-identity.md), not a
claim that every consumer preserves association after reconnect. Compound identity
and other realization policies remain unimplemented.

Current handles provide `neutralize()` followed by explicit `commit()` to release
all inputs transactionally without resetting identity, battery metadata, protocol
state or host-owned outputs. Optional output order is service-observation order,
not cross-device hardware chronology. All handles expose retained transport and
cleanup diagnostics; terminal library state alone does not prove host removal.
See [ADR-0011](adr/ADR-0011-neutralization-and-observation.md).

Switch Pro generates a locally administered unicast address per creation. The
handle returns it and accepts restoration via `SwitchProOptions::with_identity`.
USB status and device info encode the same address in their respective byte
orders. UHID also uses the display-order address as its requested uniq, with a
fresh physical path each time. Uinput has neither a USB controller-info channel
nor a unique-ID setter. The identity behavior is source-backed by
`swpro-l0-consumer-sdl-open-order`, `swpro-l0-device-info02-fields`,
`swpro-l0-consumer-sdl-mac-serial-guid` and `swpro-l0-consumer-linux-mac-uniq`.
The [SDL USB status address-order claim](https://github.com/anderstvoss/controller-protocol-research/blob/a67781e2412eceea9440d20dbb350ad5d3352c25/records/claim/swpro-l0-consumer-sdl-usb-status-address-order.json)
records the exact reversal. Live identity acceptance remains WIP.

## Post-106 extension seams

Native HID specifications carry a complete realization target. The shared UHID
provider can be configured for `linux.uhid.usb` or `linux.uhid.bluetooth`, validating
exact selection and controller-owned bus metadata before preflight/open. Existing
curated controllers retain their USB manifests. Bluetooth metadata over UHID is
not radio/link/pairing support. See [ADR-0012](adr/ADR-0012-multiple-uhid-targets.md).

`gr_hid::Runtime::update_protocol` supports transactional caller-driven protocol
configuration. It clones, edits and validates before installation, rejects closed
sessions, and preserves accepted report/reply bytes. Controller-owned attachments
and bounded status queues remain personality concerns, separate from compound
host components. [ADR-0014](adr/ADR-0014-protocol-edits.md)
is supported by a synthetic test-only Wii-like prototype.

A synthetic resource experiment establishes a controller-owned typed value and
explicit snapshot/discard pattern after terminal cleanup; no generic memory API
or filesystem helper is introduced. Implicit teardown never persists resources.
See [ADR-0013](adr/ADR-0013-persistent-resources.md).

Native independent controls, target visibility and consumer mapping are separate
facts. Unknown raw visibility cannot be inferred from macro functionality. The
[SDL differential workflow](SDL_DIFFERENTIAL.md) reports missing measurements and
expected/unexpected differences without converting source evidence into physical
truth. Production Wii Remote remains positively gated on later authorization.

### Application facade ownership

The seven typed root handles are newtypes around a private `Controller<F>`. Its
compiled family adapter supplies typed service dispatch; one owner coordinates
audio failure, deadlines, diagnostics and audio-first terminal cleanup. Shared
forwarding is generated with `macro_rules!`; controller-native edits and protocol
validation stay in curated code. Crate-private `from_parts` constructors support
the same deterministic provider-injection tests without exposing a public
construction bypass. Creation rollback continues to preserve the initiating
error together with all cleanup failures.

### Opt-in live topology validation

Native topology consumers retain a controller-owned configuration in their
opt-in topology owner; fixed-family sessions gain no fields. Configuration and
state candidates are validated before either is installed or the generation
advances. Native callers without that configuration fail closed rather than
silently dropping protocol edits. Both current and candidate configurations
must accept neutralized state, so removing a held optional control requires
neutralization. No provider I/O occurs during acceptance.

Topology edits use controller-owned typed operations deriving their control ID;
an independent ID cannot authorize an arbitrary edit closure. Full candidate
validation additionally prevents an operation from leaving an absent control
active. The fifth-family fake-provider tests cover this on native uinput and
HID; production Wii still owns its legal attachment combinations and mappings.

### Root audio crate boundary

`gr-root-audio` owns controller audio objects, backends, USB worker sessions and
the optional native PCM bridge. It depends on supporting contracts and curated
controllers, never on `virtualgamepad`. The application root retains typed
controller selection, association and initiating/cleanup error mapping through
thin adapters. Private lifecycle extension methods call supporting integration
functions so extracting ownership adds no public inherent method to the frozen
root audio types. Fake backend support is opt-in for deterministic tests.

USB audio factories resolve existing compiled profile tags through registry
metadata; the root no longer supplies magic tag bytes. Broker/worker protocol
framing and version constants do not change. Wire fixtures formerly housed in
`gr-dualsense-wire` live verbatim under `gr_controller_wire::dualsense`.

The [synthetic receiver fixture](spec/receiver-aggregate-fixture.md) proves
controller-owned slot/companion transitions over existing stateful HID runtimes
and RequiredGroup. Receiver registry metadata names hosted families; the test
entry advertises no target. Actual Puck wire policy and presentation epochs remain
separate scoped work.

The [demo topology editor](spec/demo-topology-editors.md) uses compiled registry
membership and one current-shape renderer. Typed native conversion and family
output decoding live in adapters; the GUI coordinator has no per-family branches.
This internal workspace SPI does not expand the ordinary-root API.

### D2 retained outputs and typed capabilities

Step 10c (#176 owner comments 6325147128 and 6328169640) forwards
`host_outputs()` from the curated session through the ordinary family facade.
Accepted output state and revisions survive observation loss and close; required
request/reply handling remains controller-owned. Step 21c (#203) adds a
private worker-control snapshot operation. The USB thread publishes the latest
typed values before enqueueing optional observations. The application caches
validated snapshots during service and receives the final state after orderly
worker shutdown.

`ControllerSurface::output_kinds()` describes the selected realization alongside
legacy event-code outputs. Registry kinds describe native family capabilities
(Xbox uses evdev rumble); uinput exposes only conventional rumble and Xbox UHID
exposes none. `InputTopology::typed_inputs()` adds native pressure, capacitive,
relative 2D, point-set and load-cell metadata, validated with the existing topology
and immutable live-subset rules. Existing families declare no new inputs. These
are read-only compiled descriptors, not runtime profiles or mutable generic state.
Display/speaker vocabulary declares no implementation or subsystem; ADR-0023
continues to govern future in-band subsystems.

### Wii Remote C5 native boundary

The compiled `wii_remote` package keeps buttons, raw acceleration, IR point slots,
accessory state and the independent MotionPlus bridge in typed native state.
Host LED/rumble intent has a separate retained-state type. The ordinary-root API
is unchanged; supporting package types are not a new root constructor. Family
registration grants no broker tag, USB/audio profile or gadget realization.
The package owns dynamic evdev companions and Bluetooth-bus UHID semantics;
providers remain generic transport endpoints. Typed EEPROM snapshots and live
attachment subsets use the opt-in C2 seams without changing ordinary handles.
