# Wii Remote C5 package

Wii Remote provides `linux.uinput` and `linux.uhid.bluetooth`. C7 exposes
its typed handle at the ordinary `virtualgamepad` root.
This is a source-backed compatibility implementation under assessment, with the
per-feature dispositions in
[`acceptance/virtualgamepad.wii-remote.toml`](../acceptance/virtualgamepad.wii-remote.toml).
It is not physical-reference or whole-controller acceptance.

TODO(alpha2-final): Wii speaker Dolphin host run (G6) and P6 retail SDL/Dolphin reruns.

### Realization levels

| Realization ID | Level | Mechanism | Permission |
| --- | --- | --- | --- |
| `linux.uinput` | Generic | uinput | needs uinput access |
| `linux.uhid.bluetooth` | Native HID | UHID | needs UHID access |

## P6 retail uinput rumble probe

On 2026-11-21, the stock `scripts/wii-evdev-rumble-probe.c` was run twice
against virtualgamepad `2e18a9c3faeaf0ee4835882f7b264ed7ad004ed4`.
Both runs completed the kernel uinput FF upload, play, stop, and erase
sequence; retained rumble state changed off, on, off. All three owned
event nodes disappeared after two closes. This is bounded live Linux
uinput consumer/software-intent evidence, not proof of physical motor
delivery or a new test on the merged descriptor. See
[the Wii tracker result](https://github.com/anderstvoss/virtualgamepad/issues/158#issuecomment-7072384755).

## P6 pinned retail HID descriptor

The generated 217-byte `wii-p6-retail-plus-rvl-cnt-01-descriptor` fixture
comes directly from the research capture of one retail RVL-036 Wii Remote Plus
advertising `Nintendo RVL-CNT-01`; its two SDP reads and a bound hidraw read
agreed. Claims:
`wii-p6-retail-plus-rvl-cnt-01-descriptor-observed` and
`wii-p6-retail-plus-rvl-cnt-01-descriptor-comparison`.
It retains the Game Pad application collection, report directions, IDs and
payload lengths of the W2/W8 interim model, but changes vendor-page main-item
flags from Variable (0x02) to retail Array (0x00). The pinned research fixture
is the source of the compiled bytes; the historical C5 synthetic fixture is
not modified. The descriptor is reused by Original and TR realizations as a
compatibility choice; the single observed Plus unit does not validate those
other revisions. W8 speaker configuration/data decode and acknowledgements
remain; decoded speaker journal records are source-model evidence only, while
playback remains unavailable. hid-wiimote, SDL and Dolphin
must be rerun locally against the merged commit; prior results do not qualify
this replacement.

## Native ownership and use

At the ordinary root, call
`create_wii_remote(CreationOptions::new(realization), WiiRemoteOptions::default())`
for an Original Remote. Choose `RealizationId::LINUX_UINPUT` or
`RealizationId::LINUX_UHID_BLUETOOTH`. Use `with_revision` to select the model
and `with_eeprom_image` to supply a validated image. Original and TR have
distinct device IDs. Early integrated Plus and undeclared targets reject.
See [the application API](APPLICATION_API.md) for root lifecycle and association.

Creation generates a locally administered unicast Bluetooth address unless the
caller supplies a validated `WiiRemoteIdentity` with `with_identity`. Save
`identity().bytes()` for later restoration with `WiiRemoteIdentity::from_bytes`.
Each creation gets a fresh physical path. On Bluetooth-bus UHID, the primary
input component in `association().components()` exposes the requested synthetic
label through `requested_unique_id()`. Use `identity()` for the typed address. The research covers
`hid-wiimote` device recognition (`wii-original-remote-consumer-revision`),
SDL initialization (`wii-w4-sdl-3-2-10-no-reattach`), and Dolphin's path probe
(`wii-gap-consumer-dolphin-hidapi-usability-probe`). It does not establish how
those consumers interpret a Bluetooth address in uniq. Uinput exposes the typed
identity on the handle and a physical correlation path on the node. Its provider
has no unique-ID setter, so its association has no requested uniq.

The handle exposes native buttons, ten-bit accelerometer inputs, four optional
IR points, Nunchuk/Classic inputs, and fourteen-bit MotionPlus inputs. `attach`
changes the compiled live subset; `current_topology` and `topology_generation`
report it. Same-kind input edits preserve initialization. Extension replacement
emits a disconnect/reconnect status sequence so the kernel re-probes its ID.
Inserting or removing MotionPlus while a downstream extension stays attached
also emits both edges, because it resets that extension's initialization.
Host Stop retains attachment edits without queuing notices or arming deadlines;
Start reports the current status once, without replaying stopped edits.
Native uinput companions prepare before installation; a failed prepare leaves
the old attachment intact. Required host requests are handled before optional
observations. Wait on `readiness()` even while inputs are idle, also watching
writability when `wants_write()` is true. Call `service` on readiness or deadline;
use periodic service only for `Readiness::Poll`. The descriptor is borrowed until
close. `dropped_output_events()` counts optional observation loss, without changing
retained intent. Recompute
`next_service_in` after edits, commits and service. No measured firmware cadence
is invented.

`host_outputs` returns retained accepted intent, independent of observation loss.
On uinput only conventional rumble has an output channel; the two conventional
magnitudes collapse to the one native binary motor. Four LED bits are meaningful
on the Bluetooth-bus HID path. These values do not prove physical output delivery.

EEPROM is an opaque caller-imported value beginning at zero. Its caller-chosen
extent is a model boundary, capped by the source-backed sixteen-bit address
window; it is not a retail-size or factory-calibration claim. The HID host can
read/write this image, with exact negative replies for invalid spans. The image
has sticky resource dirtiness separate from input dirtiness. After explicit or
error close, choose `KeepSnapshot` or `Discard`; the first choice wins. Drop,
consumer close and host lifecycle events do not export anything. The library
chooses no file path and claims no filesystem durability. Uinput has no addressed
memory channel and rejects a nonempty import.

The supporting API also accepts immutable caller-imported extension calibration.
Start with `WiiExtensionCalibration::default()` and call `with_motion_plus`,
`with_nunchuk` or `with_classic` for each block, then pass the result to
`WiiEepromImage::with_extension_calibration` before creation. Each builder
validates its block. Validation checks the MotionPlus CRC32 and the
two additive checksum bytes on Nunchuk/Classic. It does not repair bytes, infer
factory values, or certify physical calibration. The snapshot retains these
blocks alongside EEPROM; `bytes()` still returns only EEPROM bytes. No imports
are selected by default. Missing blocks retain the exact error 7 response.

Reads at extension offset `0x20` use the addressed device. An inactive MP answers
at A6; an active MP answers at A4 in modes `04`, `05` and `07`. Inactive MP
permits an initialized downstream Nunchuk/Classic to answer at A4. This follows
`wii-gap-dolphin-emulated-motionplus-modes-passthrough` and the existing identity
routing. Imported MP data is returned in at most 16-byte chunks; a request
straddling any block fails whole before a prefix is sent. No downstream copy at
`0x40`, Nunchuk/Classic calibration mirror at `0x30`, encrypted workflow or Classic Pro resource
is inferred. Host writes cannot mutate calibration. Attachment changes reset
register initialization but preserve the caller's imported resource.

Layouts and checksums cite `wii-gap-dolphin-motionplus-crc32-calibration`,
`wii-gap-dolphin-nunchuk-calibration-layout`,
`wii-gap-dolphin-classic-calibration-layout` and
`wii-gap-dolphin-calibration-additive-checksums`. Uinput rejects calibration
imports before opening a provider because it has no addressed memory channel.
The API checker covers both the ordinary root and the separate Wii supporting
snapshot. Consumer acceptance
and physical calibration remain separate gates.

Speaker control is acknowledged without producing audio. Reports `0x14` and
`0x19` retain enable/mute intent, apply the shared rumble bit, and send the
standard `0x22` error 0 ACK only when bit 1 requests it. The enable flag appears
in status; status requests preserve both controls. Writes through `0x16` to
A20000–A20009 store bounded control-register bytes and receive an ACK. Reads
retain error 7: the cited register records establish writes but do not decide
the read contract here. Out-of-block and straddling writes keep error 7 without
storing a prefix. These controls do not create an audio stream or audio endpoint.

For `0x18`, live protocol admission advances the S1 decoder on the accepted
candidate and journals source-model configuration, disposition and bounded
samples alongside the shared rumble and original report. Accepted speaker
register writes are typed configuration records; enable/mute remain typed
control operations. Rejected writes do not advance the decoder. The journal
reports explicit gaps under pressure. No audio ACK, mixer, sink or playback is
provided. See [Wii speaker decode](WII_SPEAKER_DECODE.md). This is source
evidence only, not physically verified; the Dolphin host run is pending.
Uinput has no HID output or addressed register channel; its rumble is unchanged.
Evidence: [wii-gap-wiibrew-speaker-control-reports](https://github.com/anderstvoss/controller-protocol-research/blob/a67781e2412eceea9440d20dbb350ad5d3352c25/records/claim/wii-gap-wiibrew-speaker-control-reports.json),
[audio-wii-dolphin-control-and-stream-reports](https://github.com/anderstvoss/controller-protocol-research/blob/a67781e2412eceea9440d20dbb350ad5d3352c25/records/claim/audio-wii-dolphin-control-and-stream-reports.json),
[wii-gap-wiibrew-speaker-init-config-registers](https://github.com/anderstvoss/controller-protocol-research/blob/a67781e2412eceea9440d20dbb350ad5d3352c25/records/claim/wii-gap-wiibrew-speaker-init-config-registers.json), and
[audio-wii-dolphin-speaker-register-model](https://github.com/anderstvoss/controller-protocol-research/blob/a67781e2412eceea9440d20dbb350ad5d3352c25/records/claim/audio-wii-dolphin-speaker-register-model.json). The speaker-enabled status flag
`0x04` cites `wii-gap-wiibrew-status-20-resend`; it retains accepted enable
intent and does not establish audio playback. The journal is a source-model
accepted-output stream; the pure decoder remains a supporting API.

The demo creates Wii handles and provides native controls, extension selection
and typed IR editing. Battery metadata uses `controller.battery()` and
`controller.set_battery(WiiRemoteBattery::new(raw))` on the root and curated
handles. The raw byte is separate from input snapshots and survives input edits,
attachment changes and neutralization. EEPROM configuration uses the supporting
API. `inputs()` borrows `WiiRemoteInputs`; copyable `status()` reports revision,
MotionPlus presence, battery and topology generation. The protocol owns battery
and retains its last accepted value after close. Detached editors keep attachment
presence separately from native input levels and can project extension payloads
with `WiiRemoteInputs::set_extension_values` before same-frame edits. Live nodes
still require `WiiRemoteController::attach`; input transactions reject attachment
kind changes and non-neutral MotionPlus samples while absent. To clear attached
levels use `controller.neutralize()`, or clone `controller.inputs()`, neutralize
the clone and pass it to `set_inputs`. Default inputs describe extension `None`
and cannot clear levels on an attached extension. Live callers should read
`controller.current_topology()`; `inputs().projected_input_topology(...)` only projects a
detached editor's topology with explicit attachment context. Wii
association and provider diagnostics are explicitly unavailable in the demo
ordinary-root lab view. Interactive desktop/game acceptance remains untested.
The final input/status contract and neutralization rules are recorded in
[ADR-0025](adr/ADR-0025-input-model.md) and the
[consumer migration table](ALPHA_API_MIGRATION.md#alpha1--alpha2-final-consumer-table).

## Realization limits

- Uinput follows the six `hid-wiimote` interface names and capability sets: core,
  accelerometer, IR, Nunchuk, Classic and MotionPlus. It advertises Bluetooth
  bus 5 and, for the Original, version 0x8601, like the `hid-wiimote` nodes of
  the one measured retail Original remote (#158 comment 7061259225). It cannot
  express the kernel consumer's nonzero fuzz. Minimum,
  maximum and flat values match the extracted source table. Decoder values can
  exceed the advertised ABS bounds; they are preserved, including the missing
  IR 1023/1023 sentinel. There is no explicit evdev point-visibility/blob field.
- Wii LED-class and `power_supply` endpoints belong to the HID kernel driver;
  plain uinput cannot provide them. Its target surface states this limitation.
- Bluetooth-bus UHID uses Nintendo identity and the pinned retail RVL-036
  descriptor with Generic Desktop/Game Pad collection and vendor-page Array
  fields. That capture covers one Plus advertising RVL-CNT-01, not the other
  revisions using the same bytes. Bus 5 is local kernel metadata: no radio,
  pairing or BlueZ.
  The Original reports version 0x8601, measured on one retail remote. No -TR
  value has been measured, so -TR keeps version 0.
- SDL and Steam pick a gamepad mapping from device identity. On a real remote
  and on Bluetooth-bus UHID, native A shows as gamepad B and native B as
  gamepad A in Steam's tester. That is the consumers' real-remote mapping, not
  a vg swap. When uinput advertised USB bus 3, it got a generic mapping: A and
  B unswapped, and 1, 2, +, - and the D-pad unmapped (#158 comment
  7061259225). Uinput now presents the real remote's identity, so the same
  mapping is expected, but this has not yet been re-measured in Steam.
- Classic Pro wire identity, early Plus discrimination, encrypted extension
  workflows, factory calibration/default registers, retail EEPROM size and
  visible extended/full IR blob metadata remain **No evidence**. Basic point
  coordinates and no-point data shapes are implemented; unsupported visible
  blobs reject rather than silently disappear.
- Speaker playback and physical validation remain separately gated under D7,
  Brief 16 S1 and ADR-0023. USB-bus UHID is a fixture-only experiment, outside this production
  package. Actual Bluetooth remains deferred to #164.

For Brief 16 S1 (journal source evidence; Dolphin host run pending), the pinned Dolphin-source
records [audio-wii-dolphin-pcm-adpcm-rate](https://github.com/anderstvoss/controller-protocol-research/blob/a67781e2412eceea9440d20dbb350ad5d3352c25/records/claim/audio-wii-dolphin-pcm-adpcm-rate.json) and
[audio-wii-dolphin-yamaha-adpcm-nibbles](https://github.com/anderstvoss/controller-protocol-research/blob/a67781e2412eceea9440d20dbb350ad5d3352c25/records/claim/audio-wii-dolphin-yamaha-adpcm-nibbles.json) describe the emulator's
sample decoding and state, not a physical Wii Remote timing reference.
See the [Dolphin speaker implementation, lines 22–139](https://github.com/dolphin-emu/dolphin/blob/e1d35f666cc35f6ead55d32ea2679df44d04da72/Source/Core/Core/HW/WiimoteEmu/Speaker.cpp#L22-L139)
and [output handling, lines 362–399](https://github.com/dolphin-emu/dolphin/blob/e1d35f666cc35f6ead55d32ea2679df44d04da72/Source/Core/Core/HW/WiimoteEmu/EmuSubroutines.cpp#L362-L399).
[audio-wii-dolphin-real-speaker-gate](https://github.com/anderstvoss/controller-protocol-research/blob/a67781e2412eceea9440d20dbb350ad5d3352c25/records/claim/audio-wii-dolphin-real-speaker-gate.json) and
[audio-wii-dolphin-real-speaker-pacing](https://github.com/anderstvoss/controller-protocol-research/blob/a67781e2412eceea9440d20dbb350ad5d3352c25/records/claim/audio-wii-dolphin-real-speaker-pacing.json) concern Dolphin forwarding and
input pacing, not hardware speaker acceptance. Keep
[audio-wii-dolphin-volume-range-discrepancy](https://github.com/anderstvoss/controller-protocol-research/blob/a67781e2412eceea9440d20dbb350ad5d3352c25/records/claim/audio-wii-dolphin-volume-range-discrepancy.json) unresolved and
[audio-wii-speaker-physical-acceptance-unknown](https://github.com/anderstvoss/controller-protocol-research/blob/a67781e2412eceea9440d20dbb350ad5d3352c25/records/claim/audio-wii-speaker-physical-acceptance-unknown.json) unknown.
The source-model journal is backed by these decode claims and deterministic
fake-provider tests, not by a physical run. No delivered PCM or playback claim.

## Bounded host evidence

On Linux 6.12.113+deb13-arm64 aarch64, the ignored host probe at
`ccb98dc1a4fd384a20bf0c7015fd0115c006798e` observed the exact owned UHID object bound
to `wiimote`. All six interface names and key/axis masks matched the independently
extracted golden. Nunchuk attachment, Nunchuk-to-Classic replacement and standalone
MotionPlus appeared. A `power_supply` endpoint existed. Kernel evdev rumble
upload/play/stop/erase succeeded and reached retained native intent. The owned
object disappeared after idempotent close.

All four LED brightness writes failed with EACCES. Live numeric absinfo ranges,
fuzz/resolution, sensor delivery, IR tracking, calibrated motion, SDL's HIDAPI Wii
driver and Dolphin were not measured. Kernel initialization setting an LED is
not a successful user LED-control test. These missing cells remain explicit.

The source and virtual-host records are in
[research PR 17](https://github.com/anderstvoss/controller-protocol-research/pull/17):
`wii-c5-bt-host-binding`, `wii-c5-evdev-native-values` and the four
`wii-c5-*-host-run` experiments. The acceptance manifest pins their reviewed
research revision. No fixture is a physical capture.

The C5 review fixes were checked on the same Linux 6.12 host at tracked-clean
`1b431cd5eabdf55c5c84091311c15f8105a25c87`. The unchanged ignored probe passed
once, including kernel rumble and owned-node cleanup; all four LED writes remained
permission-denied. A separate temporary supporting-API harness observed Nunchuk,
then both Nunchuk and MotionPlus after insertion, then Nunchuk without MotionPlus
after removal, and disappearance of the owned HID object on close. This bounded
interface observation does not establish sensor or application acceptance. No
research record or historical timing sample was changed.

## W1 bounded follow-up observations

[Part A PR 235](https://github.com/anderstvoss/virtualgamepad/pull/235) is the
implementation tested at clean `50161b913d0f82950c292465625e9cdd8854daf2`.
[Research PR 22](https://github.com/anderstvoss/controller-protocol-research/pull/22)
retains five original `wii-w1-*` experiments, structured fixtures, executable and
source hashes, and the original bounded probes under `tools/wii_w1`. The current
manifest pins research main `732ca43c397f710e1632d825dbc03ccaf5637ad9`, which
retains the W1 records through merged research PR 22. The earlier C5 paragraphs and timing table
remain historical observations of their own exact revisions.

On the same Linux 6.12.113+deb13-arm64 aarch64 host, the W1 probes opened all six
owned interface roles for each realization. Live minimum, maximum, flat and
resolution matched the source table; kernel fuzz was 2 for accelerometer/IR/
Nunchuk, 1 for Classic and 4 for MotionPlus. Uinput reported fuzz 0, its documented
provider limitation. Selected explicit inputs delivered these consumer values:

| Native input | Delivered event values |
| --- | --- |
| Accelerometer 600/400/512 | 88/-112/0 |
| IR point 123/234; other points absent | 123/234; missing 1023/1023 |
| Nunchuk stick 150/100; accel 600/400/512 | 22/-28; 88/-112/0 |
| Classic left 50/20, right 20/10, triggers 4/9 | 18/-12, 8/-12, 18/8 in source event order |
| MotionPlus 9000/8000/8192, all slow | 0/-1728/7272 in source event order |

Explicit neutral transitions restored the expected native values, including
accelerometer-512 and IR missing 1023/1023 outside the advertised limits. This is
selected-value virtual delivery, not physical calibration, a full-domain sensor
test or a first-valid-neutral creation oracle. Unchanged core buttons have no
evdev edge, and this probe opens nodes after initialization. Each helper's fd
count returned 4→4, owned nodes disappeared, and close remained idempotent.

The strengthened ignored probe asserted raw battery 192→kernel capacity 75,
rumble upload/play/stop/erase and retained native intent, replacement of Nunchuk
by Classic, and owned-HID disappearance. All four LED brightness writes still
returned EACCES 13; initialization LED intent is not user LED-control acceptance.

SDL's installed Debian 3.2.10+ds-1 runtime was selected explicitly, avoiding the
separate local 3.5.0 installation. Both runs set HIDAPI=1, HIDAPI_WII=1,
WII_PLAYER_LED=1 and ALLOW_BACKGROUND_EVENTS=1. With normal controller-only HID
filtering the synthetic vendor-page collection was absent; setting
HIDAPI_ENUMERATE_ONLY_CONTROLLERS=0 exposed it, but owned hidraw O_RDWR returned
EACCES 13. SDL instead opened the owned core through evdev:11 buttons, 0 axes,
0 hats and no accelerometer/gyro sensors. Rumble reached retained intent through
that fallback. RGB LED failed; a successful player-index setter is not proof of
LED delivery. The core stayed connected across extension edits, but this is no
Wii HIDAPI extension or sensor acceptance.

The existing Dolphin Flatpak 2609a (commit
`a22e93a81ac2898f9a4cd69bbcbaa7b8de52262f7b6f5cc4eb18211a3bd25d7e`)
ran offscreen with a fresh in-sandbox profile, Real slot 1, continuous scanning and
controller-interface connection enabled. The exact owned hidraw existed inside
its sandbox but could not be opened. No internal backend discovery/connection,
report modes, memory reads, extension initialization or MotionPlus activation
was established. No ROM/emulation session was used; bounded timeout124 is
termination, not application acceptance. Uinput has no HID endpoint for either
of these HID-specific consumer cells.

These historical runs kept `wiimote` bound and made no root, installation, udev,
unbind, permission or module-policy change. Anders subsequently confirmed the
five temporary per-node grants authorized by
[the owner decision on 176](https://github.com/anderstvoss/virtualgamepad/issues/176#issuecomment-6347519179).
The later granted reruns are separate new records in
[research PR 28](https://github.com/anderstvoss/controller-protocol-research/pull/28),
not retained by this pin. The manifest preserves the historical blocked results
and missing neutral oracle; it does not claim that grants are still pending.
Research pin adoption does not adopt independent `wii-gap-*` protocol behavior:
Classic Pro, early Plus, descriptor and other existing refusals remain unchanged.

## Creation and removal timing

Ten cycles were recorded at N1 and N4 for each realization, using the same
hashed executable built from tracked-clean `ccb98dc`, for 100 total samples.
The first cycle is labelled cold; subsequent cycles warm. N sessions coexist
before removal. All operation error lists were empty, owned nodes disappeared,
and fd/thread/input/hidraw counts returned to baseline for all four runs.
Consumer-open permission failures, the missing first-valid-neutral oracle and
unrun SDL discovery remain in the records.

| Realization | N | Warm samples | API return p50 ms | Close return p50 ms | Close return max ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| uinput | 1 | 9 | 0.463 | 133.010 | 157.876 |
| uinput | 4 | 36 | 1.478 | 140.902 | 185.018 |
| Bluetooth-bus UHID | 1 | 9 | 0.152 | 8277.520 | 9364.405 |
| Bluetooth-bus UHID | 4 | 36 | 0.243 | 4130.361 | 8300.427 |

These are historical distributions for the pinned implementation, without a
latency budget or a final-head performance claim. The later native-value parity
fix changes emitted values; the measurements are not silently relabelled. Early
kernel initialization can make UHID removal take seconds. Peer servicing and
initialization state differ between N1 and N4, so these numbers do not establish
parallel throughput or a general performance advantage. The longer functional
probe services initialization before close; it has a different timing scope.

Reproduce the structural checks and bounded probe with:

```bash
cargo test --locked -p gr-curated-controllers wii_remote
cargo test --locked -p gr-curated-controllers --test acceptance_manifests
cargo test --locked -p gr-curated-controllers --lib bluetooth_host_binding_extensions_outputs_and_battery_probe -- --ignored --nocapture
cargo run --locked -p xtask -- acceptance --controller virtualgamepad.wii-remote --realization linux.uinput --cycles 10 --concurrency 1 --out /tmp/wii-uinput-n1.json
```

Use `--concurrency 4` for N4 and `--realization linux.uhid.bluetooth` for the
Bluetooth-bus case. The host probe requires appropriate UHID/event permissions
and a C compiler; it never changes permissions or module policy. Generic timing
runs currently commit the Wii neutral state; native press/release behavior has
separate deterministic regressions and is not a first-neutral delivery oracle.

## Part C documentary protocol adoption

Research main `732ca43c397f710e1632d825dbc03ccaf5637ad9` separates documentary
protocol descriptions from physical evidence. The following behaviours cite
its records; none establishes retail fidelity or a firmware report clock.

- Unsolicited extension-status notifications pause data until a valid host
  report 0x12 selects a mode again. ACKs and memory replies continue while
  paused. Solicited status 0x15 does not pause data
  (`wii-gap-wiibrew-status-20-resend`, `wii-gap-wiibrew-data-report-powerup-default`).
- MotionPlus deactivation 0x55 at 0xA400F0 ACKs and publishes unplug/current-port
  statuses atomically. Initialized downstream state survives, data pauses, and
  inactive 0xA600FA retains the previous 04/05/07 plus 05 suffix
  (`wii-gap-wiibrew-motionplus-deactivation`). No downstream means no plug flag.
- EEPROM reads ignore the high address byte and intersect the caller image
  with documented host window[0, 0x1700). Out-of-window or straddling reads error;
  the full imported image remains available for explicit terminal resolution.
  Writes retain caller-image bounds and Dolphin-qualified 0x22 errors; the
  documentary 0x21 error disagreement and physical write protection remain open
  (`wii-gap-wiibrew-eeprom-address-mirroring`,
  `wii-gap-dolphin-out-of-range-write-ack`, `wii-memory-size-hypothesis`).
- Classic uses existing format 01. Writes 01/02/03 to 0xA400FE explicitly return
  error 7 rather than accepting an unimplemented format
  (`wii-gap-wiibrew-extension-data-format-selector`). MotionPlus pass-through
  field moves and alternating records retain existing encoding and now have
  independent decoders (`wii-gap-wiibrew-motionplus-passthrough-field-moves`).
- Acceleration fragments remain restricted to acceleration-bearing modes,
  including the interleaved Z fragments. Existing IR ACKs and opaque camera
  setup do not accept visible extended/full IR or invent init delays
  (`wii-gap-wiibrew-data-report-powerup-default`,
  `wii-gap-wiibrew-ir-initialization-uncertainty`).

Encrypted workflows and Classic Pro stay refused. EEPROM images remain
opaque, length-validated caller imports, with no invented checksums or per-device
factory values (`wii-gap-extension-calibration-checksum-unknown`,
`wii-gap-classic-pro-full-id-physical-unknown`). The subsequent W2 owner decision on #158 authorized the interim synthetic
Game Pad collection described below. P6 later superseded its descriptor bytes
with the bounded retail capture; the W2 consumer observations remain historical.
Permissions, consumer discovery and timing remain separate acceptance questions;
the earlier C5/W1 measurements are never relabelled as Part C measurements.

## W2 interim descriptor and Part C follow-up

Owner option B on #158 comment 6354044408 authorizes an independently authored
synthetic Generic Desktop/Game Pad Application collection. Its byte fields stay
on vendor page 0xFF00 with the existing Variable flags. All report directions,
IDs and payload lengths were unchanged at W2; speaker IDs 14/18/19 were absent.
The historical `wii-c5-functional-descriptor` fixture still records C5 and is
used to verify the historical report body. W8 later appends source-sized speaker
control reports and data handling for rumble only, without playback. No rnconrad candidate bytes were
copied or used as a template. The P6 retail fixture subsequently replaced this interim
descriptor (#238); these historical W2 observations are not P6 consumer runs.

Unsupported active MotionPlus A4FE selectors now use the same atomic deactivation
path as 55 at A400F0: ACK, unplug/current-port statuses, data pause and preserved
inactive suffix/downstream initialization. This is the explicit software policy
chosen by the W2 handoff, not newly authenticated retail selector behavior.
The regression covers every unsupported byte for all three active modes, plus
queue admission and the no-downstream case.

The manifest adopts `wii-w1-granted-led-host-run` at retained research main
`16df95a3f8353a08cd12b81a24e15d67cdb4a6bf`. All four brightness writes succeeded
and reached retained intent on the granted Part A virtual device. This supports
bounded software LED intent, not physical light delivery or whole-controller
acceptance. Earlier blocked W1 and C5 records remain historical.

## W3 diagnosis and bounded evidence adoption

Research main `c380e6b5dc8d2fa0289deb5711a8858541a7ae03` retains W2 and the
WiiBrew subpage research. The manifest separates default HID enumeration/open
and initial Wii-enabled HIDAPI claim from sustained SDL acceptance, which stays
WIP after the observed disconnect. This changes evidence dispositions, not the
interim descriptor or protocol model.

The unchanged-main W3 trace observes unsolicited Nunchuk status, prompt host
report 0x12 reselection and resumed DATA. Repeating the bounded sequence with
explicit application commits still disconnects the old HIDAPI joystick; the
actual-default evdev control remains connected. Pinned SDL 3.2.10 source
`877399b2b2cf21e67554ed9046410f268ce1d1b2`, HandleStatus 1350–1384, requests a
mode reset and marks extension changes disconnected to reinitialize. Its
UpdateDevice 1511–1576 separately implements an inactivity heuristic. The trace
and control support the explicit host reinitialization explanation rather than
a DATA-pause deadlock. Reopening/sustained HIDAPI acceptance is not established.
No firmware clock, workaround or conflicting protocol behavior is invented.

The trace includes host reports from the bound kernel driver, SDL and the
explicit owned-node MotionPlus deactivation probe; individual driver ownership
of every host packet is not asserted. Report timestamps describe successful
virtual UHID syscall boundaries, not physical delivery or latency acceptance.
New W3 research records retain filtered report sequences and diagnostic limits;
raw application logs and identifying metadata stay private.

The historical W2 N1 input-class count 26→29 is attributable to an unrelated
USB-parent gamepad's input/event/joystick class entries: its retained udev
initialization time falls within that run. It has non-UHID ancestry and does not
match the virtual controller's association. Historical N1 remains blocked as
directed; no harness ordering change or replacement timing run is made.

The new Nunchuk six-byte and Classic format 01 documentary claims corroborate
existing packing only. Formats 02/03 stay refused; Classic Pro digital-trigger
documentation does not lift its identity refusal. Calibration/checksum and
Classic Pro physical-identity unknowns remain unknown. #238 retains the retail
descriptor work; Dolphin, radio, speaker and Balance Board are outside W3.

## W4 fixed-extension SDL scope

W4 separates a held raw-path HIDAPI claim with fixed topology from full sensor
and hotplug acceptance. On unchanged main `abb94e2` and SDL 3.2.10+ds-1, five fresh
SDL processes each observed 60 seconds with none, Nunchuk, Classic format 01,
MotionPlus, or MotionPlus+Nunchuk attached before open. All held their claims
without disconnected polls/removal events. Selected buttons/applicable axes and
core acceleration changed; Classic acceleration is not advertised by SDL.
Player-index 1/2 requests reached retained LED bits despite SDL's capability flag
being false. This is software intent, not physical light delivery.

Both MotionPlus profiles advertised/enabled gyro but polled values stayed zero.
Their full coverage experiments remain blocked; the fixed-claim cell supports
claim-held only. No complete button/axis mapping, secondary Nunchuk acceleration,
calibration, sensor rate, firmware cadence, game or physical acceptance follows.
The application explicitly drives inputs/commits; no production model changes.

The non-MotionPlus hotplug cell is `not-supported` for SDL 3.2.10, a pinned
consumer restriction: extension status removes the joystick, while a retained
raw handle prevents the unchanged still-enumerated device from being re-added.
This is a known source-supported consumer restriction.
It is separate from the overall SDL WIP cell and device realization refusals.

MotionPlus-active hotplug is not presumed safe: although status takes a different
branch, SDL `HandleButtonData` sets the same disconnect flag on downstream
presence changes in MotionPlus packets, and `HandleResponse` can do so on sensor
availability changes. Optional live active-hotplug was not run. The new consumer
claims cite 3.2.10 source at `877399b`; separately inspected release 3.4.18 at
`829a65d` and main at `8adc0f9` retain the relevant path. Neither newer runtime was run.
Full SDL restart or actual node removal is outside the no-reattach claim.

Research records use `wii-w4-*` and preserve all historical/cloud claims. No
protocol-model or descriptor change, gyro workaround, upstream report, physical
or later-controller work was introduced. The corpus stores the explicit
`evidence_role: consumer` marker in existing `applicability.scope`, preserving its
v1 schema. W4 adoption pinned merged research
`b4df2a3da3e35fdb517dd16908b0665d7c44f0a5` (research #33).

## W5 gyro consumer boundary

W5 runs on unchanged main `b23cb41` with the W4 Linux 6.12.113 / SDL 3.2.10 tuple.
Before SDL, two 20-second kernel-only MotionPlus evdev holders produce acknowledged
map 04/05 writes and changing ABS_RX/RY/RZ at the exact expected driven extrema.
Captured active packets decode both distinct drive vectors with valid gyro bits,
all slow flags and alternating Nunchuk pass-through. A new pure Rust regression
also covers both vectors and all eight slow-flag combinations; no runtime change.
The `kernel-motionplus-gyro` cell records this bounded kernel-consumer delivery.

Fresh SDL holder/control arms produce zero gyro events; the explicit kernel
holder is not a working SDL workaround. SDL-origin extension resets are observed
around initialization/open. Linux's SDL activation path omits both restoration
and cached-mode assignment. Kernel mapping/gyro can recover while SDL still
produces no gyro, and disconnects must remain explicit. Public API boundaries and
readbacks are not direct private InitDevice/cached-mode instrumentation; shared
reader/reset timing prevents attributing every zero uniquely to cached mode.
The `sdl-hidapi-wii-gyro` cell is consumer `not-supported` only for this recorded
configuration, citing the new W5 claim and runs. No universal SDL/physical claim.

The runtime requires creation-node access; the lab's temporary hidraw/LED grants
serve consumer access and output testing. The provider does not change host
permissions. No persistent setup, upstream SDL report, descriptor, radio, speaker,
Steam or later-controller work is included. H2 newer SDL is not run. Prior
research records and W4 acceptance boundaries are preserved.

Anders also requested a direct Dolphin sanity check. Two 45-second no-ROM
Flatpak 2609a runs with the correct WiimoteControllerInterface setting can open
the owned raw node, but direct backend connection/gyro reception and decoded
values remain unestablished. This is blocked, not measured zero gyro. Dolphin's
direct Wii HIDAPI path bypasses SDL; its SDL gamepad path does use SDL sensors.
No package, unbind, game, persistent profile or physical acceptance was added.

W5 pins merged research #35 at
`70606d91c124eaa40930a75d845286b66604c018`. Historical records and
previous generated fixture bytes are unchanged; only the fixture manifest pin changes.

## W7 independent consumer results

W7 ran on unchanged Wii runtime at main `840db277` after the demo W6 merge, on
Linux 6.12.113+deb13-arm64. The consumer survey supplied hypotheses, not passes.

- **Cemu ARM64 AppImage 29f2f1f: native transport works; gyro unestablished.**
  The initial PATH/Flatpak lookup missed this non-PATH AppImage; its absence
  inference is corrected by the additive follow-up. Four 35-second MP/MP+Nunchuk
  by holder/no-holder profiles, repeated with byte capture, exchange raw status,
  EEPROM, register and input reports. No-holder Cemu writes A600F0=55/A600FE=04;
  holder runs show Cemu A400 resets alongside kernel 04/05 maps. MP-only selects 33;
  Nunchuk also selects/receives 37. All arms receive EEPROM 0016/8 error 8 because
  the default caller image is empty and no image was imported. Calibration and
  decoded application gyro remain unestablished; raw 37 delivery is not a gyro
  oracle. No Cemu gyro acceptance cell is added. See the
  [AppImage follow-up](../protocol-research/docs/wii-w7-cemu-appimage.md).
- **xwiishow/libxwiimote 2-4.3: bounded gyro/normalization pass.** The exact owned
  wiimote HID enumerates; MP+Nunchuk mode 05 and both driven gyro triples produce
  changing events. Static offsets 10/20/30 subtract exactly per axis. Nunchuk is
  detected but its requested interface bit is not opened by this version; no
  Nunchuk library-event or calibrated-rate claim. The new
  `xwiimote-motionplus-gyro` cell is bounded to UHID; uinput lacks its required HID
  parent/wiimote-driver discovery contract.
- **evtest 1.35: repeatability control passed.** The owned MP-only node reports
  changing ABS_RX/RY/RZ with mode 04 over 12 seconds, supplementing the existing
  kernel gyro evidence without rewriting W5 packet validation.
- **RetroArch 1.20.0 Debian udev: generic controls pass on both realizations.** An
  original no-content input diagnostic sees changing core and Nunchuk controls
  over 600 frames with explicit lab bindings. Accel/gyro activation returns false
  on all 8 ports; held FDs at 4/8 seconds are core and Nunchuk, no sensor sibling.
  This installed version has no udev joypad sensor callbacks, unlike the newer
  surveyed RXYZ fallback. The new `retroarch-udev-generic` cells accept only those
  generic controls, not complete printed-label mappings or gyro. Both frontend
  processes reach their 25-second bounds after the diagnostic shutdown request.
- **Dolphin 2609a Flatpak: direct scanner checkpoint blocked.** Separate sandbox
  raw open and enumeration/open trace-positive-control checks pass. Both 35-second
  no-ROM MP/MP+Nunchuk Dolphin traces contain no owned enumeration or I/O. Direct
  scanner enumeration is the first unestablished checkpoint; status write,
  Connect, ControllerInterface AddDevice and gyro remain unestablished. Dynamic
  hooks do not identify an internal activation/filter failure. No new Dolphin
  acceptance cell or inference of measured zero gyro.

Anders installed the requested packages and confirmed the five temporary grants
supplied locally. The agent performed no grants, sudo, unbind, persistent policy
change or game-content injection. The initial Dolphin pilot overlapped child
lifetimes across profiles and cannot support independent comparison. A fresh,
human-granted repeat verified exact-profile child cleanup between both 35-second arms (two TERM, no KILL). Both corrected traces
stayed empty; separate raw-access and trace controls passed again. All owned
consumers and sessions closed idempotently; HID, raw, LED and original uinput nodes
were verified removed. Raw reports, paths, identities, terminal output and private
profiles are not public fixtures. No Wii model/codec/descriptor/API/dependency
change or physical/calibration/radio/whole-controller promotion follows. The
existing SDL gyro acceptance cell is unchanged.

Initial W7 evidence merged in research [#41](https://github.com/anderstvoss/controller-protocol-research/pull/41)
at `b4b68006837540e128901226cc275e4727c97eb8`. The corpus provides five scoped
`wii-w7-*-host-run` experiments, reduced fixtures, source/tool hashes and original
probes; [W7 details](../protocol-research/docs/wii-w7-consumer-runs.md).

The Cemu repeat used fresh app profiles on one reused UHID, with no cold-device
isolation claim. All eight app instances and external holders closed between
arms, then owned HID/raw/LED nodes were removed. No uinput device was created in
this repeat. Temporary grants were supplied locally and confirmed by Anders;
process-only raw-input/radio guards made no persistent host policy change.

W7 Cemu follow-up pins merged research
[#42](https://github.com/anderstvoss/controller-protocol-research/pull/42) at
`8cad518c2d3961dbd332e9d6d94e975c9ca4f94c`. The Wii acceptance
header is updated alongside its adopted corpus revision. The protocol-research
checker now resolves every acceptance evidence ID at that manifest's declared
revision and requires the revision to be within the adopted pin's history;
older valid declarations remain allowed. The new deterministic regression rejects
a newer record referenced by an older declaration, an unknown revision and a
revision beyond the adopted pin. Existing SDL cell bytes remain unchanged.

The adopted research pin also includes the test-discovery repair in
[#43](https://github.com/anderstvoss/controller-protocol-research/pull/43):
`e5256908f56e57d9910bbc6ae1b283492d743483`. The corpus tests load the Cemu reducer
relative to their source file, so parent-checkout discovery follows the same
path as research-root discovery. The repair changes no evidence records or
runtime helpers.

## W8 native consumers with caller calibration

W8 first records seven baseline arms, then six imported-block arms on merged
code `5a11e507ac973c23ca10beb36edb44fc35034376`. The research pin and acceptance
cells distinguish successful virtual observations from consumer limitations.
No imported image becomes a default, and no physical, calibrated-rate, audio,
radio, game or whole-controller acceptance is inferred.

| Consumer arm | Bounded result | Limit |
| --- | --- | --- |
| Native Dolphin 2503, MP | Imported MP calibration succeeds in two chunks; mapping view shows changing A, acceleration, two basic IR points and gyro | Explicit bindings, synthetic caller resources and UI gyro auto-calibration period zero; not rate accuracy or all-controls acceptance |
| Native Dolphin 2503, MP+Nunchuk | Mapping device visible; active mode 5 | A400F6/4 returns error 7 before MP calibration; changing motion not established |
| Cemu ARM64 AppImage 29f2f1f, MP | Base EEPROM read succeeds | Coexistence identity/init exchange includes A600FA error 7; decoded state unobserved |
| Cemu ARM64 AppImage 29f2f1f, MP+Nunchuk | Base read and 44 mapped A40020/16 reads succeed | Returned data matches MP's first half; not a clean Nunchuk-calibration or decoded-gyro pass |

The native Dolphin transport arms are bounded to 180 seconds each. MP includes
an additional 150-second mapping observation; it lists the Bluetooth
ControllerInterface device and shows changing application indicators. Its
acceleration preview displays 1.37 g and 2.27 g under the lab image; these labels
are not a physical calibration claim. Basic IR points are caller-driven only
in basic-capable report modes. No Real Wii Remote slot or game content is used.

The MP+Nunchuk F6 window is a known model boundary. Its 12,128 reads receive
12,128 error 7 replies, so it does not reach the MP calibration request. No new
register, codec, descriptor or API change is implemented to bypass that result.
A failed setup is not evidence of zero gyro or physical incompatibility.

The clean Cemu no-holder preflight was blocked by a foreign browser companion
holder before launch. Separate 35-second coexistence arms ran with that known
holder present, without opening a runner holder or modifying a foreign process.
Native requests are directly attributed; shared kernel traffic is not assigned
to a sole actor. The held MP+Nunchuk replies match the correctly mapped MP bank;
this does not establish application interpretation as Nunchuk calibration.
Those initial coexistence arms do not verify the clean Nunchuk path; the follow-up below does test delivery. Decoded Cemu gyro remains unverified.

All completed consumers exited and the shared temporary producer closed
idempotently; its HID, hidraw and four LED nodes were verified removed. Raw
captures, screenshots, identities and paths stay private. The adoption retains
the bank-isolation regression from the test-only `ec95e9a` followup, preventing
a missing addressed block from falling back to another device's calibration.


After the browser holder closed, two clean 35-second Cemu comparisons passed
no-holder preflight on a fresh producer with the same resources. The runner
opened no holder; the kernel remained bound. MP again made no extension
calibration read. MP+Nunchuk received 18 successful A40020/16 replies: 17 match
the imported Nunchuk block and one matches MP first half under shared mapping.
This establishes Nunchuk calibration delivery beyond the earlier refusal,
without proving application interpretation or decoded motion. Repeated
initialization remains the next unestablished checkpoint. Earlier coexistence
records are retained; no further register or API behavior is added. Fresh owned
nodes and consumers were verified gone after the clean comparison.


Cemu setup-order analysis narrows the boundary: MP has one IR setup and later
status/report-mode polling, while its native A4 initialization writes and
identity read receive error 7 after shared mapping changes. MP+Nunchuk has
19 repeat IR setups, preceded by successful calibration, successful identity
or present-extension status. Cemu's pinned provider reselects mode/IR from
status and extension state; it does not await ACKs in that path. The captures
lack timestamps and do not support a missing-ACK timeout or a unique actor
cause. This remains a consumer/shared-kernel limitation, without a model fix.


W9 Part A adopts research main `77dad7408cbdb9d3738059de85e6f366eeabce59`,
including W8 evidence merge `0870a91` (research PR #45) and the source-only
Dolphin attachment brief (research PR #46). The current corpus has 160 Wii
claims; its new attachment hypotheses do not promote the W8 live results or
implement compatibility shims. The `dolphin-controllerinterface-wii` cell is
scoped to MP-only with caller imports. MP+Nunchuk and Cemu retain their recorded
limits; future compatibility options and reruns belong to separate PRs.


W9 steering adopts research main `bd1357c70eeeca4a91b29e34671765e6a05ea5c0`
with research PR #47 (166 Wii claims). Cemu `29f2f1f` has a consumer source
limitation: its report `0x37` MotionPlus visitor operates on an extension variant
without MotionPlus (`wii-gap-cross-cemu-motionplus-visitor-unreachable`), and its
exported motion sample supplies zero angular arrays
(`wii-gap-cross-cemu-exported-gyro-zero-sample`). No virtualgamepad change can
produce exported Cemu gyro at that pinned version. The W8 shared-kernel setup
requeue observations remain a separate scope line; decoded motion is unobserved.

F6 and A40040 are Dolphin-specific setup gates; other consumers decode
MotionPlus without them (`wii-gap-cross-cemu-fa20-no-f6-40` and
`wii-gap-cross-linux-kernel-sdl-layer-contrast`). They are not universal
prerequisites and any future shims remain compat-class. Active passthrough
A40020 retains MP calibration, A40040 is the child copy, and inactive A40020
is the child's own calibration; the banks must never alias.

### Demo caller calibration files

In the Wii Remote creation card, Advanced options lets you choose an optional
EEPROM image and MotionPlus (32 bytes), Nunchuk (16 bytes) and Classic (16 bytes)
calibration files. Choose file opens the demo's directory browser; Go and Parent
navigate it, and selecting a file retains its path for creation. Clear removes a
choice. No image, factory value or preset is supplied by the demo.

Creation reads and validates each selected file before opening the provider,
using `WiiEepromImage::import` and the `WiiExtensionCalibration` builders. Size,
checksum, CRC and file-read errors use the existing creation-error display.
The EEPROM API bounds the address window; it does not invent an EEPROM
checksum contract. Block layouts are cited by
`wii-gap-dolphin-motionplus-crc32-calibration`,
`wii-gap-dolphin-nunchuk-calibration-layout`,
`wii-gap-dolphin-classic-calibration-layout` and
`wii-gap-dolphin-calibration-additive-checksums`.

The file controls are disabled for uinput because it has no EEPROM or extension
calibration address channel. HID choices remain visible and retained for a
switch back to HID, but are not read or applied to uinput creation.


## Faithful versus compat behaviour

The provenance classes describe register behaviour, not acceptance of a physical
remote. Faithful means WiiBrew, physical evidence or independent consumer
codebases agree; compat means a consumer requires plausible behaviour without
independent physical readback. The project still aims at a full faithful model.

| Register behaviour | Class and records | Remaining limit |
| --- | --- | --- |
| Unencrypted child initialization/identity, known MP selectors and identity | Faithful: `wii-kernel-extension-init`, `wii-c5-extension-identifiers`, `wii-kernel-motionplus-pass-through` | Revision and physical fidelity remain separately bounded |
| IR and speaker control-register writes | Faithful control layout: `wii-c5-camera-no-points`, `wii-gap-wiibrew-speaker-init-config-registers` | No camera blob metadata or physical speaker playback |
| Caller EEPROM storage and imported calibration windows | Compat source-model resource policy: `wii-dolphin-memory-routing`, `wii-gap-dolphin-motionplus-crc32-calibration` and child layout records | No factory defaults, physical writable-map or calibrated-rate claim |
| Unsupported active MP selector deactivation | Compat existing bounded policy: `wii-gap-wiibrew-motionplus-deactivation` | Only known documented deactivation is faithful; other selectors are not a retail claim |
| Active F6 child-ID mirror, fixed F7 | Compat: `wii-gap-dolphin-attach-passthrough-four-byte-id-f6`, `wii-w9-f7-fixed-preparing-compat` | F7 is always 0x02 when served, never 0x00 or a readiness value. No challenge; 0x50 stays error 7 |
| Active A40040 child calibration copy | Compat: `wii-gap-dolphin-attach-active-passthrough-calibration-copy-40` | Exact imported 16 bytes only, never repaired or supplied by default |

`WiiRemoteOptions::with_motionplus_passthrough_id_mirror` and
`with_motionplus_passthrough_calibration_copy` set independent creation-time
switches. Both default on by owner decision. The demo displays the switches from
the registry and disables them on uinput, which has no addressed HID register
channel.

Each shim applies only in active mode 05 with Nunchuk or mode 07 with Classic.
Turning either off restores the prior error 7 independently. MP-only mode 04,
inactive MP and absent or mismatched downstream extensions do not expose either
window. A400FA remains MP's own identity. Whole requests crossing F5/F6, F9/FA,
3F/40 or 4F/50 are refused before any prefix is returned; F5 is unmodelled and no
byte is invented to make a straddling request succeed. Within the mirror, F7
is fixed at 0x02 across repeated reads and polling.

The three calibration banks are distinct: active A40020/32 is MP's block,
active A40040/16 is the attached child's exact imported block, and inactive
A40020/16 is the child's own block. No alias or fallback between those banks is
allowed. Detach, replacement and missing imports never expose a stale copy.

To promote or retire either shim, an owner-authorized physical capture must
compare inactive child FA/6 and 20/16 with active F6/4 and 40/16 in mode 05,
scoped by external, integrated and TR revisions. F7 progress and challenge
readback would separately settle its fixed preparing policy. Until then both
remain compat, without physical or game acceptance. Part D will compare native
Dolphin MP+Nunchuk on/off and preserve MP-only Dolphin plus kernel evdev controls;
no such new consumer pass is claimed by this code change. Cemu gyro is outside
the lab scope at its pinned source-limited version.


## W9 compat consumer controls with the kernel bound

Part D tests code PR #256 at actual runtime head
`ebc3a030685e476242a4d6df96e17e14862e0398`, with both compat switches on and
off in separate virtual devices. The later owner integration head `fd21d9a`
adds prior adoption/docs/tests and a source comment; it changes no Wii runtime
behaviour. Experiment records retain the exact tested head.

| Arm | Bound and result |
| --- | --- |
| Native Dolphin 2503 MP+Nunchuk, on | Corrected 180-second repeat: 14,334 F6/4 error 7 replies; MP 20/32 and child 40/16 not reached |
| Native Dolphin 2503 MP+Nunchuk, off | 180 seconds: 14,659 F6/4 error 7 replies; same unreached calibration checkpoints |
| Native Dolphin MP-only, on | 150 seconds: exact MP calibration in two chunks and changing mapped gyro, acceleration and basic IR |
| Kernel evdev MP-only, on | Fresh 12-second control: ABS_RX/RY/RZ each change between two values; reused post-Dolphin node was absent before the earlier evtest attempt |

After native mode 05 mapping, each MP+Nunchuk arm has one combined A400F0=55
write and zero such native Dolphin writes. This is non-Dolphin output consistent
with bound hid-wiimote reinitialization, followed by inactive-bank probing.
Identical shared requests are not uniquely assigned by payload alone, and no
kernel stack trace is claimed. The first unpassed checkpoint is F6 with the
shim state gate unavailable, not a missing caller calibration block.
No model state gate, driver binding, bank alias or challenge behaviour changes.

The first on pilot is excluded because its coordinator exited at timeout before
recording orderly cleanup; a corrected isolated-process repeat verified cleanup
between consumers. The first reused kernel preflight stopped before evtest
because the MotionPlus node had disappeared after Dolphin. A fresh MP-only
control retaining its initial topology passed; this is not post-Dolphin recovery
acceptance. All temporary devices and owned consumers closed idempotently, with
HID/raw/LED removal verified. Raw logs, bytes, screenshots and identities remain
private. No Cemu gyro, physical, rate-accuracy, radio or game acceptance follows.
The MP+Nunchuk ControllerInterface cell is not extended to a pass.


These reduced results are adopted from research PR #50, merged as
`ceaa48a30b57485a0ef687800c09c4e197e8868e` (178 Wii claims, 99 corpus tests).
The W9 MP-only control used mode 05 without a child; the earlier W8 mode 04
observation remains separate evidence. No F6 or child-copy gate is required in
that MP-only state.


## Wii Remote Plus P1 creation policy

`WiiRemoteRevision::Tr` is shown as **Wii Remote Plus** under Advanced options;
the enum and internal -TR name remain unchanged. The family ID remains
`virtualgamepad.wii-remote`, with Plus-scoped rows in its acceptance manifest.
EarlyIntegratedPlus remains refused. No Original acceptance is inherited.

For an inactive Plus, A600FA/6 defaults to `00 00 A4 20 00 05`. The suffix is
faithful-class source evidence from two independent consumers, recorded in
`wii-gap-plustrace-wiiuse-builtin-id-and-classic-gap` and
`wii-gap-plustrace-cemu-builtin-identity-nonactivation`; it is not physically
measured. The two leading zero bytes remain the existing unknown bytes.
The Plus-only `motionplus_inactive_id_external_style` creation option is off
by default. When enabled it serves `00 00 A6 20 00 05` for pinned Cemu's
activation check. The GUI labels it compat, shows it only for Plus and disables
it for uinput. Cemu gyro export remains out of scope. Original ignores the
option and retains its external MP identity and existing deactivation policy.

After F0 deactivation, both Plus ID styles retain the previous mode byte,
following `wii-gap-wiibrew-motionplus-deactivation` for the external model.
The integrated Plus post-deactivation byte is unknown; this reuse is a model
policy, not physical evidence. Fresh inactive IDs still have mode byte 00.
Active IDs remain `A4 20 <mode> 05` in modes
04/05/07 for both revisions. FE/1 and FE/2 are bounded identity slices; invalid
F9/FF straddles fail as whole reads. F6, 0x40 and fixed F7 0x02 retain the same
active passthrough scope, caller imports and independent creation switches;
0x50 remains error 7. No calibration defaults or descriptor changes are added.

The physical status extension bit for a bare Plus across activation remains
unknown in the pinned records. Existing software behavior is retained: clear
while inactive, set when MP is mapped even without a child. Built-in presence
is not a physical assertion about that downstream status bit. A deterministic
test pins the unchanged behavior; no new faithful status-bit claim follows.

The original Plus step added the creation option to the supporting API.
C7 exposes the same options type through the ordinary root. Source pin: research main
719befa86bbff044cb0cdc524d66085a4b610800 (232 Wii-prefixed claims), including W9f #62, Plus P1 #63, W9g #66
and activation-status source review #65, plus W9h #71 and W9i #72. Earlier kernel-bound
Plus qualification is recorded separately as wii-p1-* in research PR #63.
The W9h and W9i acceptance rows below adopt independent bounded Plus results; none
is inherited from Original. #258 gates release use of the special-driver
window. Physical captures remain deferred under #52.


### Activation re-attach status compatibility (W9g)

The `motionplus_activation_reattach_status` option defaults to
true for Original and Wii Remote Plus. Activation from inactive
while the extension bit is already set queues an unplugged status then the
current status. Active mode switches keep the single status with the option on
or off. The existing reporting pause still requires a host 0x12
reselection. With the option off, the previous single status remains. An
initial MP-only activation from a clear bit still sends one status; deactivation
keeps its existing pair. The demo exposes the switch under Advanced, labelled
compat and disabled for uinput, which has no addressed HID status channel.

This is owner-approved compatibility behavior. Merged research #65 supplies
`wii-gap-mpstatus-dolphin-emulator-detect-model`: Dolphin's emulated detect pin
models the activation pair with a downstream child. Its
`wii-gap-mpstatus-dolphin-mode-and-child` records no intrinsic detect-pin pulse
for an already-active mode switch, the basis for the inactive-only trigger.
`wii-gap-mpstatus-wiibrew-transition-bounds` distinguishes documented
deactivation and report-mode reselection from an unestablished universal
activation pair. These are emulator/community sources, with no hardware record;
the label remains compat and physical activation fidelity remains unmeasured.

F6, F7, the separate 0x20 and 0x40 banks, caller calibration and error 7 at 0x50
keep their existing scope. W9g #66 records an Original generic-bound decoded
gyro/Nunchuk-stick pass with the option on, the reporting pause with it off,
and the F6-off error gate. All arms activate from inactive, so narrowing the
trigger requires no host rerun. These consumer results are separate from
physical fidelity; #258 still gates release use of generic binding.


### W9g bounded consumer acceptance

W9g research #66 records Original-only kernel and native Dolphin arms at code
7445bfa (test-only follow-up f918725). Both bound kernel/xwiimote gyro regressions
pass, with two driven values per axis over 18 seconds. The new Nunchuk status
edge is observed; no A4/A6 F0=55 occurs in the first 18 seconds after mapping.
The first re-initialisation writes coincide with reader-close cleanup.

Native Dolphin 2503 passes bounded decoded gyro and Nunchuk stick only with
**hid-wiimote not bound (test/dev host setup, #258)**, **activation re-attach
compat on** and **F6 mirror on**, with caller synthetic EEPROM/MP/Nunchuk
calibration imported. It re-sends 0x12 after mode 05, reads F6 with fixed F7 0x02,
and receives distinct MP 0x20/32 and child 0x40/16 blocks matching the imports.
Owned-window samples provide the decoded oracle. The raw trace counts 4480 MP
and 4479 child frames after mapping over the full 180-second consumer bound,
including setup: 24.888889 and 24.883333 frames per second. This is a measured
count denominator, not timing, physical-rate or game acceptance.

The edge-off control keeps both register shims on and reproduces the W9f pause:
no post-map 0x12 resend, F6 read or data frames. The F6-off control keeps the edge
and copy on; 0x12 is re-sent but F6 returns error 7 before calibration. Raw MP
and child frames arrive while the decoded view stays stationary. Neither raw
transport nor frame count establishes a decoded consumer pass on its own.

A preliminary private profile used incorrect directional Nunchuk input names.
The native 2503 source names signed X/Y inputs; a corrected fresh profile was
rerun and is the sole accepted stick result. Original mode 05 exercises and requires the F6/F7 mirror and re-attach
option on this path. The 0x40 copy remained on in all arms; its necessity was
not isolated, so its acceptance cell remains unchanged. Classic mode 07 and
Plus have separate W9h qualification below; none is inherited from this W9g run. Corrected-run buttons are not separately qualified. Prior bound-kernel
Dolphin contention remains a recorded limitation. Cemu gyro remains out of scope.

The manifest records the bounded pass and exact preconditions as `virtual-live`.
Activation remains compat with the merged #65 source provenance above; #258 still
gates release use. No binding-mode creation option or other API/model change is
introduced by adoption. All consumers and devices were closed and removal verified.

### W9h: copy isolation, Classic and independent Plus acceptance

W9h research #71 records a kernel-bound Tr MP+Nunchuk gate and four generic
native Dolphin 2503 arms, all with imported synthetic caller calibration.
The kernel gate changes evdev/xwiimote gyro and has no A4/A6 F0 re-initialisation
in the first 18 seconds after mapping; the first writes occur at reader-close
cleanup after 22.2 seconds. This does not establish physical timing or calibration.

Original Nunchuk copy-off keeps re-attach and F6 on, reaches MP calibration,
then receives error 7 at child 0x40/16. Decoded gyro and Nunchuk buttons still
respond, but the correctly bound stick stays centered. Compared with the W9g
copied-block pass under the same imports, this isolates copy necessity for the
decoded Original Nunchuk stick on this path. Copy is not shown necessary for
gyro, all child controls, Classic or Plus. The copy cell now records only that
scoped requirement; active MP and child calibration banks remain distinct.

Original Classic mode 07 passes changing decoded gyro, both sticks and selected
A/B button transitions. The F6 and both calibration reads succeed after mode
reselection. Caller Classic data derives from pinned Dolphin emulator constants
and checksums, not invented retail data. Other buttons/triggers are not separately
qualified; there is no Plus Classic pass or consumer workaround.

Tr MP+Nunchuk has independent decoded gyro/stick passes with the default built-in
inactive ID policy and an external-style ID control. Both styles pass, so the
external-style option is not shown necessary for native Dolphin. An initial
Plus run had insufficient saved stick sampling; it is retained as partial and
excluded from complete stick acceptance. A repeat in a fresh consumer profile
on the same device captured opposite decoded stick positions with dense owned-window sampling and separate gyro
samples. No Original acceptance is inherited by Plus.

These bounded passes require the recorded configuration: **hid-wiimote not bound
(test/dev host setup, #258)**, **activation re-attach compat on**, **F6 mirror on**,
with calibration copy on and imported synthetic blocks. Copy necessity is isolated
only for Original Nunchuk stick; Classic/Plus shim necessity is not independently
isolated. Exact caller blocks match the successful reads. Raw post-map frames
and full-consumer rate denominators are transport observations, not decoded,
physical-rate or timing oracles. No radio, game, release or whole-controller
acceptance follows. All consumers and virtual devices were closed; node removal
was verified. No model, API, descriptor or runtime behavior changes are adopted.

W9h Plus scope: the fully sampled default-option repeat used the same virtual
device after mode 05 deactivation, with pre-map inactive FE mode byte 05. The
preliminary fresh-device run had byte 00 but insufficient decoded stick sampling.
That W9h repeat did not qualify fresh mode 00 decoded stick or a controlled
fresh-device ID-style comparison. The separate W9i evidence below closes that gap.

### W9i: fresh Plus mode 00 acceptance

Two independent fresh Tr MP+Nunchuk devices, one default ID option and one
external-style option, pass the same native Dolphin 2503 ladder. Neither had
a previous consumer, activation/deactivation or host output. Each consumer
reads A600FE/1 = 00 before its first mode 05 activation, re-sends 0x12, and
reads F6 plus exact imported MP 0x20/32 and Nunchuk 0x40/16 calibration. Dense
owned-window sampling captures opposite decoded stick positions; independent
motion samples show changing gyro. Native post-map A400F0=55 and A600F0=55
counts are zero. Post-map MP/child counts are 4483/4483 and 4483/4482 over
180 seconds, without a guaranteed or physical rate claim.

Same runtime, imports, stimulus and isolated profile setup; only ID style differs.
Both native FE mode bytes are read back, but full inactive identities are source
configuration. These results replace the retained-mode caveat on the two Plus
Nunchuk cells. All W9h test/dev binding (#258), compat and synthetic-calibration
preconditions remain; no Original inheritance, new shim necessity, whole-control,
physical, game, radio or release qualification. No kernel rerun or runtime change.
Both consumers and devices closed with verified HID/raw removal.

## Known limitation — hid-wiimote allocation failure

On a host with 4 KiB pages, the observed Linux 7.3 build needed an order-8
contiguous block (1 MiB) for Wii device state. Memory fragmentation can prevent
that allocation for either a physical Remote or a virtual UHID Bluetooth
instance. `wiimote_hid_probe()` calls `wiimote_create()` before parsing the
descriptor, and returns `ENOMEM` if allocation fails.
[Linux v7.3 probe and allocation](https://github.com/torvalds/linux/blob/v7.3/drivers/hid/hid-wiimote-core.c#L1633-L1701)
Linux 6.12 uses the same embedded output queue layout.
[Linux v6.12 queue layout](https://github.com/torvalds/linux/blob/v6.12/drivers/hid/hid-wiimote.h#L97-L107)

The demo checks the free block counts before creating a Wii on UHID Bluetooth
and warns if no zone has a free block of order 8 or higher. Creation proceeds.
If the kernel driver fails to bind to the created device, the demo shows the
same guidance as a possible cause. A host owner can compact memory once and
retry, or reboot if compaction does not help.

```sh
echo 1 | sudo tee /proc/sys/vm/compact_memory
```

## Known limitation — rare close stalls from host readers

A Wii Remote `linux.uhid.bluetooth` close or Drop can rarely block for one to
several seconds. This happens when another process makes `hid-wiimote` send a
command while the UHID device is being destroyed. Examples are a battery
`capacity` read (UPower, udev or the kernel's power-supply worker) or an evdev
open (for example `systemd-logind` opening the IR node). The driver then waits
for a reply that UHID can no longer deliver, up to its own timeout. On the
arm64 VM this hit about 6 of 4,000 early closes. The close drain answers every
request that reaches it before destroy. A longer drain would only move the
window and slow every Wii close. A kernel-side fix that cancels these waits on
removal is tracked for after Alpha 2. Close off any latency-sensitive thread.
Evidence: [close-latency audit](../reviews/uhid-close-latency-audit.md),
section 7, and #532.

## Explicit EEPROM Save and Load

`WiiEepromImage` contains the exact caller-selected EEPROM extent and bytes,
plus optional validated accessory blocks. A complete round trip uses
`bytes()` and `extension_calibration()`, then the latter's `motion_plus()`,
`nunchuk()` and `classic()` accessors. Reconstruct with
the matching `WiiExtensionCalibration` builders, `WiiEepromImage::import`, and
`with_extension_calibration`. Missing blocks remain missing; unknown EEPROM
bytes are preserved. These accessors return immutable values, not mutable
fields or a Debug serialization contract. No filesystem dependency or file
policy exists in the library.

Close terminally before calling `resolve_resource(KeepSnapshot | Discard)`.
Active sessions reject disposition, and the first terminal choice wins.
A failed caller export leaves the kept image available for retry. Cleanup
errors remain independent. Discard never changes a file. Drop, consumer
open/close and host STOP/START do not save or select a disposition. Uinput
rejects nonempty image/calibration imports: it has no addressed-memory channel.

In the demo, select a Wii UHID Bluetooth instance and **Save EEPROM…**, then
choose a filename in the system Save dialog.
This stops the service worker, closes the controller, keeps its terminal image
and writes the file. The closed instance stays listed so failed saves can be
retried, including after cancelling and reopening the dialog. Removing it or
quitting releases the in-memory snapshot without writing. Provider failures
also retain a closed Wii handle for an explicit later save. Cleanup diagnostics
are shown independently of file success. No live-snapshot API is used.

In Wii creation's advanced options, **Load EEPROM…** selects a complete saved
envelope; separate **Raw EEPROM bytes** and accessory-calibration imports remain available
as an alternative. A saved envelope is rejected on the raw-byte path to prevent
nesting it inside another image or bypassing model/version validation. Selecting an envelope clears raw imports and vice versa.
The system Open dialog also selects the separate raw/calibration imports.
Cancelling either system dialog preserves choices and does not close a controller
or write a file. Select the matching model revision before creating a fresh
instance. Validation happens before any provider is opened. Early integrated
Plus creation remains rejected by its existing identity-evidence gate; storing
that revision in an envelope does not lift the gate or authorize relabeling it. The envelope restores resources, not live
inputs, attachments, compatibility options, report modes or transport state.
Uinput disables these HID imports with an explicit limitation.

### Bounded Original virtual EEPROM result

On Linux 7.3.0-1-mainline, an Original virtual instance imported the private
reference envelope and bound to the kernel driver. Kernel and Dolphin base
accelerometer calibration readbacks matched the private reference. An
acknowledged virtual write appeared in the first save. A fresh virtual instance
loaded that envelope and saved identical bytes, then removed all owned nodes.
The recorded result covers Original virtual import, addressed reads/writes and
terminal Save/Load. The reference image stays private.
[Owner-host result](https://github.com/anderstvoss/virtualgamepad/issues/162#issuecomment-6735616471)

### Demo envelope version 1

All integers below are little-endian except for the accessory blocks, whose
bytes retain their original validated layout. The format is demo-owned.

| Field | Encoding |
| --- | --- |
| Magic | Eight bytes: ASCII `VGPWEEP` followed by NUL |
| Schema | u16, value 1 |
| Family | u8, value 1 (Wii Remote) |
| Model revision | u8: 0 Original, 1 Early integrated Plus, 2 Tr |
| EEPROM extent | u32, 0 through 65536 |
| Optional-block flags | u8: bit 0 MotionPlus, bit 1 Nunchuk, bit 2 Classic; other bits rejected |
| EEPROM | Exactly extent bytes |
| Calibration | Present blocks only, in flag order: 32, 16, 16 bytes |
| Checksum | u32 IEEE CRC32 of every preceding byte |

Wrong version, family/model mismatch, invalid extent/presence/length, trailing
bytes, truncation, CRC mismatch and invalid accessory calibration are rejected.
CRC32 detects accidental corruption; it is not authentication. There is no
inferred retail extent or normalization of unknown data.

The writer uses a mode-0600 exclusive temporary file in the selected existing
directory, syncs its data, and atomically renames it over the chosen file. Failures
before replacement preserve the previous file. Failed temporary cleanup is
reported and may leave a private temporary file; retry still uses the same
snapshot. The parent directory is not synced, so power-loss/crash durability
is not claimed. The demo creates no directories and rejects save destinations inside Git
checkouts, including symlinked directories. Paths are chosen by the user,
never derived from a device request or serial; no elevated permission is needed.
This is optional per-user storage, separate from device-access permissions (#258).

### Private physical EEPROM reads

Real EEPROM content, calibration values and content hashes must never enter a
Git checkout, fixture, log, issue, PR or research record. Keep private files
outside all checkouts, in the reader's per-user private storage directory;
directories are 0700 and files 0600. The `.wii-eeprom` extension is ignored.
`python3 scripts/check-private-wii-eeprom.py` and its script tests reject index
blobs containing an envelope's magic, or any tracked dump-extension filename.
Never copy real images elsewhere without the owner's explicit approval.

`scripts/read-private-wii-eeprom.py` is an explicitly invoked, unprivileged
physical reader. The owner first confirms the Bluetooth Nintendo HID identity,
then handles any temporary driver handoff and per-node ACL. Raw hidraw mode requires
`hid-generic` ownership to avoid competing kernel calibration reads. It sends
only EEPROM memory-read output report 0x17, one request at a time, for the
merged documentary range 0x0000..0x16ff. It never sends 0x16, register requests,
status, LED, initialization or report-mode commands. Any error stops the read;
no alternate addresses are probed or partial dump saved. It stores a complete
demo envelope under a caller label, without replacing an existing dump. Optional
accessory blocks are absent because physical register reads are not authorized.
Alternatively, the owner can pipe an exactly bounded read from the kernel's
read-only debugfs `eeprom` interface into `--from-stdin`. That kernel interface
serializes EEPROM 0x17 requests under its own command lock, avoiding calibration
read races without unbinding the driver. Only the owner runs any privileged
source read; the ordinary-user envelope writer never elevates. No raw bytes are
printed or stored in a checkout. Availability is kernel/configuration dependent.
No physical size, calibration or consumer acceptance is claimed by fake tests.

Owner-assisted acceptance remains separate: create a Wii UHID Bluetooth instance,
use a host-modified or explicitly imported image, save, load into a fresh instance,
and confirm local byte equality and complete node cleanup. For private real
images, also compare kernel and SDL/Dolphin calibration behavior locally. Publish
only pass/fail, number of Remotes and each extent; no content-derived values.
