# Typed rumble records — realization audit

The original source review was pinned to [virtualgamepad `324d250`](https://github.com/anderstvoss/virtualgamepad/tree/324d250bb01a5ddbfc1dd189513d4c9160429ee1) and [research `6fc8a2d`](https://github.com/anderstvoss/controller-protocol-research/tree/6fc8a2d4d8a48a8f025d98ac8448e46c0f97ea7d). The typed decode accessors below are now compiled on `main`. Deterministic records and scoped host observations do not assert physical motor response. **Optional output events and retained snapshots are not the accepted-command VG-2 journal.**

| Family | Relevant realizations | Current root typed view |
| --- | --- | --- |
| DualSense | uinput FF; USB/BT UHID | Native trigger report/effect types, including `DualSenseTriggerEffectUpdate`; use `decode_dualsense_trigger_effect` for supported payloads. BT actuation and physical fidelity remain unverified. |
| DualShock 4 | uinput FF; USB output 0x05 and BT output 0x11 | `DualShock4OutputEvent::rumble()` returns `DualShock4Rumble` for recognized reports or playback. The BT payload requires its valid flags and CRC. |
| Switch Pro | uinput FF; USB/BT UHID motor words | `SwitchProOutputEvent::rumble()` and `SwitchProRumble::decode` describe supported encoded words, not physically measured HD-rumble amplitude/frequency. |
| Xbox 360 | uinput FF; standard HID USB input | `Xbox360OutputEvent::rumble()` exposes conventional playback; `Xbox360Rumble::decode_xusb` is **source-only**, not a report admitted by this USB HID realization. |
| Wii Remote | uinput FF; BT-bus UHID shared rumble bit | `WiiRemoteOutputEvent::rumble()` returns a binary-intent `WiiRemoteRumble`. No speaker PCM playback follows from this output. |
| Xbox Series | uinput FF; BT-bus UHID output 0x03 | `XboxSeriesOutputEvent::rumble()` returns `XboxSeriesRumble` (conventional two-motor playback or native four-channel command). |

USB/IP does not add an XUSB-native Xbox 360 path; DS4 USB worker is separately a USB presentation. No realization, FF input envelope, GIP or journal changes are implied. Decoder tests are deterministic synthetic fixtures; no physical run.


## Native fields and mappings

- Xbox Series Bluetooth 0x03: ID-excluded eight bytes, mask bits 0/1/2/3 select weak/strong/right-trigger/left-trigger; the four raw magnitudes are 0–100, duration/delay are 10 ms ticks, loop count is raw. The record retains even unselected magnitude bytes; consumers must consult the mask. The same pure validator is used by report admission and decoding. FF playback uses integer division by 655 (0–65535 → 0–100, consistent with the existing product regression); no trigger/mask/timing bytes are invented. Claims: `xbox-series-sdl-bluetooth-rumble`, `xbox-cgap-descriptor-example`, `xbox-series-xpad-trigger-rumble-limitation`; supplemental `xbox-series-rumble-native-fields` ([research PR #155](https://github.com/anderstvoss/controller-protocol-research/pull/155)). [Descriptor](https://github.com/atar-axis/xpadneo/blob/56b538d951300bf804f6631738603c5eb14c04f0/docs/descriptors/xbxs.md#L123-L165), [consumer layout](https://github.com/atar-axis/xpadneo/blob/56b538d951300bf804f6631738603c5eb14c04f0/hid-xpadneo/src/xpadneo/xpadneo.h#L71-L105).
- DS4 USB 0x05 (31-byte ID-excluded payload) and Bluetooth 0x11 (77-byte ID-excluded payload) share motor fields and two validity bytes; bit 0 of the first flag enables both 0–255 motor fields. Clear bit yields no update, even for nonzero raw bytes. BT requires HID and CRC flags and CRC32; parser only, not a new realization. FF maps each magnitude to its high byte, as an explicit quantization policy. Claims: `ds4-l0-consumer-rumble-lightbar-output`, `ds4-l0-device-usb05-output`, `ds4-l0-device-bt11-output`; supplemental `ds4-rumble-native-fields` (research PR #155). [Kernel layout](https://github.com/torvalds/linux/blob/4056b3c9d3c92ea45955641dbafeb9b960e146ef/drivers/hid/hid-playstation.c#L507-L539), [consumer flag/CRC convention](https://github.com/libsdl-org/SDL/blob/535d80badefc83c5c527ec5748f2a20d6a9310fe/src/joystick/hidapi/SDL_hidapi_ps4.c#L944-L970).
- Xbox 360: source-only complete wired XUSB eight-byte rumble parser; current standard-HID output event is not an XUSB report. FF maps each magnitude to its high byte (0–255), as SDL's wired consumer does. Claims: `x360-l0-consumer-sdl360-rumble-led`, `x360-l0-device-xusb-output-ff-led`. [SDL](https://github.com/libsdl-org/SDL/blob/535d80badefc83c5c527ec5748f2a20d6a9310fe/src/joystick/hidapi/SDL_hidapi_xbox360.c#L199-L215).
- Wii: bit 0 of the first payload byte on every declared output; parsing verifies ID and length, not other stateful admission rules. In FF playback any nonzero original magnitude means on; no byte quantization before the binary decision. 0x18 still discards speaker audio. Claims: `wii-gap-wiibrew-rumble-bit-retention`, `wii-c5-report-layouts`, `wii-kernel-outputs-battery`.

All FF records are derived only from playback commands: zero repetitions stops both motors, regardless of original magnitude. Upload/erase and lifecycle events are not rumble playback. Raw bytes, report IDs and original FF effects (including delay, length and repetitions) stay on the original event alongside the decoded record. The record is a pure view, not a new journal or a physical actuation assertion.

## Acceptance

Existing acceptance grades are unchanged. Decode sub-checks name deterministic tests and claims in the existing rumble cells. The two supplemental research claims are cited in descriptions rather than in the manifests' machine-resolved evidence arrays until the corpus PR lands and a separate reviewed pin update adopts it. Native XUSB and DS4 Bluetooth tests are source fixtures, not accepted VG host operations.

TODO(alpha2-final): G2 DualSense Bluetooth output decode and VG-2 journal verification.

## Kalux SDL and Steam haptics

The host run used virtualgamepad base `30a0d257d098f6430ca59baa5574a5acff207bf1`,
Linux 7.3.0-1-mainline, and SDL 3.4.20. Each SDL row used one stock UHID
controller while Steam and Dolphin were closed. The exact node was selected
under the creation's UHID sysfs ancestry. For accessible raw nodes the probe
requested HIDAPI and opened the exact hidraw path. The evdev runs disabled
HIDAPI and opened the exact input event path. The probe's version-specific
backend classifier returned no value on SDL 3.4.20, so these paths are
attributed by exact node class and the controlled hint.

The SDL main-rumble call used low-frequency `0x4000` and high-frequency
`0x8000`. Sony rows report strong/weak in 8-bit units. Switch Pro rows carry
the selected left/right HD words and their decoded relative amplitude steps.
The Xbox Series main motors are in 0–100 units. The Wii motor uses a single
shared on/off bit. The haptics result uses the submission and journal
observations. The probe's combined status also requires a scripted input sweep,
which was outside this output-only run.

| Family and UHID bus | Opened SDL paths | Rumble advertised / accepted | Matching accepted journal records |
| --- | --- | --- | --- |
| DualSense USB | hidraw and evdev | Yes / yes | `0x02`, seq 8, 13, 16 and 18, 64/128 with flags `02 00 04` |
| DualSense Bluetooth | hidraw and evdev | Yes / yes | `0x31`, seq 6, 9, 13 and 15, 64/128 with flags `02 00 04` |
| DualShock 4 USB | hidraw and evdev | Yes / yes | `0x05`, seq 6, 64/128 with flags `03 00` |
| DualShock 4 Bluetooth | hidraw and evdev | Yes / yes | `0x11`, seq 6, 64/128 with flags `03 00` |
| Switch Pro USB | hidraw and evdev | Yes / yes | `0x10`, seq 64–68, left `00 49 40 52` and right `00 89 40 62`; band amplitude steps −91 and −59 |
| Switch Pro Bluetooth | hidraw and evdev | Yes / yes | `0x10`, seq 55–57, same left/right words and amplitude steps |
| Xbox 360 USB | evdev | No / no | Unavailable. The standard HID realization has no XUSB output channel |
| Xbox Series Bluetooth | evdev | Yes / yes | `0x03`, seq 19 and 27, 25/50 with mask `0x0f` and both trigger magnitudes zero |
| Wii Remote Bluetooth | evdev | Yes / yes | `0x10`, seq 131 on and 138 off |

The sequence references identify accepted output matching each realization.
Some sessions used both SDL paths, and submission alone does not prove a
matching record on each path. DualSense and Xbox Series trigger-specific SDL
calls returned false on both sides in the paths shown, and there was no matching
trigger update. The stock probe does not emit the separate trigger capability
property. Nine SDL journals ended with `OrderlyClose` and zero reported gaps,
and all creation-owned UHID ancestors disappeared. Physical comparison was
unavailable.

Five Steam launches were checked. On launch four, a fresh DualSense
Bluetooth device appeared at the 3- and 15-second checks with zero new
type-147 errors. With a privately reused identity, the measured DualSense
Bluetooth then disappeared from the list and Steam logged new type-147
errors. The Xbox Series Bluetooth measurement also had no listed device
or available action on that launch. The fifth launch failed the same
fresh-device preflight again. Steam Identify yielded no acceptance evidence
on these attempts. The controller-list failure is tracked in
[#511](https://github.com/anderstvoss/virtualgamepad/issues/511).

Xbox Series HIDAPI could not open the exact stock hidraw node under the
current host ACL. The temporary ACL handoff did not change that access.
The original ACL and exact removal of the extra controller were verified.
The Xbox Series trigger result above applies to the evdev path.
