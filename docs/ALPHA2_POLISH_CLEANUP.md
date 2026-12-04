# Alpha 2 controller polish cleanup

Baseline virtualgamepad revision `d9cc4445bcd0901f84d10635c6b82403f0e1d765`. The virtual host tests used SDL 3.4.20.
The pinned research records link the baseline experiments to the existing claims. [Baseline host evidence](https://github.com/anderstvoss/controller-protocol-research/blob/a584c3bb43d13009eaed8127d232b86fe41723ad/docs/alpha2-polish-host-evidence.md).

## USB stock and generic binding

| Family | Stock driver | Stock closes | Privileged generic result |
| --- | --- | --- | --- |
| DualSense | playstation | 3 | ENODEV in 3 attempts |
| DualShock 4 | playstation | 3 | ENODEV in 3 attempts |
| Switch Pro | nintendo | 3 | ENODEV in 3 attempts |
| Xbox 360 | hid-generic | 3 | Already generic in all three sessions |

Three sessions per family used its stock Linux driver. All 12 exposed owned evdev and hidraw nodes, opened through SDL evdev, and removed the owned HID parent on close. SDL HIDAPI opened three sessions each for DualSense, DualShock 4, and Switch Pro, and zero for Xbox 360. The privileged comparison tried only the exact owned HID parent. The harness restored the stock driver on each `ENODEV`. Xbox 360 starts with `hid-generic`, so its three sessions also cover the generic condition.

## Steam Controller settings

Steam listed the stock USB-bus Switch Pro and displayed neutral sticks and triggers in three tester frames. Its generic arm was unavailable after the bind failures. Steam listed USB-bus DualSense and opened Gyro Calibration. Neutral, single-axis gyro, and return-to-neutral commits were acknowledged. All six frames during the gyro stimulus matched the neutral frame. The Steam gyro check remains open. The owned windows closed and their devices were removed.

## Wii Bluetooth consumers

The stock Wii driver bound, and its `uniq` matched the typed synthetic identity. Four of four synthetic EEPROM chunks matched through an exact-node hidraw ACL. After an `ENOMEM` probe and memory compaction, SDL default enumeration found one owned evdev joystick. SDL did not list the owned hidraw through its default HIDAPI configuration. The original ACL was verified before close, and the device was removed.

The baseline used the synthetic descriptor. The retail-descriptor follow-up tests each Wii Remote revision separately. [Retail descriptor PR](https://github.com/anderstvoss/virtualgamepad/pull/432).

## Synthetic calibration

The same motion stimulus produced the predicted shift in the kernel and SDL HIDAPI for DualSense USB and Bluetooth and DualShock 4 USB. A separate stress arm doubled the Sony sensor span. The kernel followed that change, and SDL stayed at its fallback value. The passing arm used an independent bounded calibration within SDL's accepted range. [SDL DualSense calibration code](https://github.com/libsdl-org/SDL/blob/release-3.4.2/src/joystick/hidapi/SDL_hidapi_ps5.c#L582-L625).

The same left-stick stimulus produced the predicted SPI calibration shift for Switch Pro on USB and Bluetooth through hid-nintendo, SDL evdev, and SDL HIDAPI. DualShock 4 Bluetooth returned the expected refusal for caller-supplied data.

## Bluetooth-bus UHID lifecycle and output

| Family | Exact evdev mappings | Exact SDL evdev mappings | Typed outputs | Separate closes |
| --- | --- | --- | --- | --- |
| DualSense | 8/8 | 1/8 | 2/2 | 2 |
| DualShock 4 | 8/8 | 1/8 | 2/2 | 2 |
| Switch Pro | 6/8 | 4/8 | 2/2 | 2 |

Both virtual instances in each pair bound to their expected stock driver and appeared in evdev and SDL. The stimulated unit's input moved in both consumers. The peer stayed neutral through the sequence, survived the first close, and closed independently. Separate timestamped rumble and LED actions matched typed output on the stimulated unit. Switch Pro used its typed HOME light. Exact SDL mapping varied by backend. The recorded counts above use SDL evdev and the exact single-control oracle.

Each timing batch ran 50 cycles with `--sdl` and no latency budgets. The baseline runner recorded the first available owned nodes before a joystick was classified. Its SDL stage reported no owned node for the requested backend. The direct-open stage also saw early access denials and missing nodes.

| Family | Concurrency | Slots | Created | Present | Direct open | SDL open | Removed |
| --- | --- | --- | --- | --- | --- | --- | --- |
| DualSense | 1 | 50 | 50 | 50 | 9 | 0 | 50 |
| DualSense | 3 | 150 | 150 | 150 | 10 | 0 | 150 |
| DualShock 4 | 1 | 50 | 50 | 50 | 1 | 0 | 50 |
| DualShock 4 | 3 | 150 | 150 | 150 | 8 | 0 | 150 |
| Switch Pro | 1 | 50 | 50 | 50 | 2 | 0 | 50 |
| Switch Pro | 3 | 150 | 150 | 150 | 2 | 0 | 150 |

## Authorized private checks

Two Original Wii EEPROM Save/Load cycles matched the private source envelope. Both virtual instances were removed. The USB DualSense read-only capture returned both requested feature reports. On each virtual DualSense bus, both reports matched after accounting for Bluetooth CRC framing, and kernel and SDL calibration and firmware matched. Both virtual realizations were removed.

## Cleanup 2 run matrix

The cleanup 2 matrix uses distinct receipt IDs for the retail Wii Original and
Plus, USB stock and generic binding, Steam Switch Pro generic, Steam DualSense
gyro, Bluetooth SDL mapping, and the six corrected timing batches. Its baseline
is `dda74f526bd40054a1552bce54e2e5e103c4941a`. [Run matrix](../scripts/alpha2-polish-matrix.json).

- Wii records driver probe completion, typed identity, synthetic EEPROM replies,
  default SDL enumeration, SDL HIDAPI claim, and Dolphin discovery separately.
- Generic binding records the stock and parameter-enabled arms independently.
  The Xbox 360 stock driver already covers the generic path. A privileged arm
  requires the original HID parameter value and a stock-binding check after
  restoration.
- The Steam gyro row records the owned endpoint, feature and output traffic,
  provider replies and motion reports alongside the calibration UI response.
- SDL mapping acceptance for these Bluetooth pads requires the default HIDAPI
  path to map each isolated control and return it to neutral. The HIDAPI-off
  evdev arm measures fallback compatibility separately.
- Timing runs N1 and N3 for 50 cycles with SDL and no latency budgets. Each row
  counts creation, appearance, direct open, SDL open and removal independently.

Use `scripts/alpha2-polish-report.py ATTEMPT_DIR SHA --row-prefix cleanup2-`
to render the receipts with separate row IDs for each backend and concurrency.

### Cleanup 2 outcomes

Full results: [cleanup 2 host evidence](https://github.com/anderstvoss/controller-protocol-research/blob/b0b4e66f344d6cc072e42578b7782e3371f7bc4b/docs/alpha2-polish-cleanup-2.md).

- Wii retail descriptor: typed identity matched for Original and Plus. Both
  hid-wiimote probes failed with `ENOMEM` before usable nodes appeared, so the
  EEPROM, SDL and Dolphin reruns remain open.
- Generic binding: all 12 stock sessions bound and cleaned up. The `ENODEV`
  from cleanup 1 matches hid-generic declining devices that a specialized
  driver claims under the stock setting. The parameter-enabled arms and the
  Steam Switch Pro generic arm remain open because the run had no privileged
  access.
- Steam DualSense gyro: Steam held the owned hidraw node and received
  successful feature replies and sustained multi-axis motion reports. The
  calibration screen still stayed neutral, so the cause remains open.
- Bluetooth SDL mapping (default HIDAPI): Switch Pro mapped 8/8. Both Sony
  pads mapped each control in isolation. Their sticks settle at SDL `+128`
  after the first excursion, which is the HIDAPI value for raw neutral `0x80`,
  so the strict return-to-initial-zero count (4/8) understates the mapping.
  HIDAPI-off evdev fallback mapped 1/8, 1/8 and 4/8.
- Bluetooth timing: every N1 and N3 batch reached all endpoints (50/50 and
  150/150 for create, appear, direct open, SDL open and removal).

## Cleanup 3 outcomes

Virtualgamepad source revision `3a6169cbf4bbbfa47e32d9142425028f5bc7b19b`.
The host used Linux 7.3.0-1-mainline, SDL 3.4.20, and Dolphin 2609.
The operator ran the privileged steps because the agent shell reported
`NoNewPrivs=1`. Both virtual device nodes were accessible.
[Cleanup 3 research evidence](https://github.com/anderstvoss/controller-protocol-research/blob/c8b4903f995e6667d4032900df2770d51f56cf02/docs/alpha2-polish-cleanup-3.md).

### Wii retail descriptor

Original and Plus completed the Wiimote probe after memory compaction.
Each HID parent's uniq matched its typed identity. Each device returned
four matching synthetic EEPROM chunks, listed one owned SDL default evdev
joystick with no owned SDL HIDAPI claim, and connected in Dolphin as a real
Remote. The operator restored both exact-node ACLs and both devices were
removed. The shared observations matched cleanup 1's synthetic-descriptor
Original baseline. Cleanup 1 had no Dolphin result in its baseline receipt.

### Generic USB driver

All three sessions per family bound to `hid-generic` with
`hid.ignore_special_drivers` set to `1`. Each exposed one openable evdev
node and opened in SDL evdev. SDL HIDAPI recorded zero exact-path opens
for all nine generic sessions and for the three stock controls in this run.
The parameter returned to its original value of `0`. Fresh devices bound to
`playstation` for DualSense and DS4 and `nintendo` for Switch Pro.

Steam opened the owned generic Switch Pro hidraw node after a qualifying
DualSense preflight. The Switch Pro did not appear in the Controller page,
and two new type `147` decode errors occurred while it was connected. The
listing and neutral-state result remains inconclusive.
[Steam controller-list issue](https://github.com/anderstvoss/virtualgamepad/issues/511).

### Steam DualSense gyro

After a qualifying stock-driver Steam preflight, both USB and Bluetooth
Gyro Calibration screens moved during a sustained stimulus and returned to
zero on all three axes. Each measured connection reused a private synthetic
identity after a five-second priming connection. Successful feature
`0x05` replies, advancing timestamps and one-byte sequence counters, and
sustained nonzero gyro reports were observed on both transports. No dedicated
motion-enable or rate request was identified. The reason the cleanup 2
display stayed neutral remains inconclusive.

### First-generation DS4

The physical first-generation DS4 was unavailable. The USB and Bluetooth
version and mapping comparisons are deferred until after Alpha 2.

### Rendered matrix

Render these rows with
`scripts/alpha2-polish-report.py ATTEMPT_DIR SHA --row-prefix cleanup3-`.
The gyro rows describe the unresolved investigation, including the verified
screen response in their counts.

| Row | Step | Family | Realization | Result |
| --- | --- | --- | --- | --- |
| `cleanup3-wii-original` | 1 | wii-remote-original | linux.uhid.bluetooth | verified (acl restored 1, dolphin connections 1, driver probe 1, eeprom matches 4, removed 1, sdl evdev joysticks 1, sdl hidapi claims 0, typed uniq match 1) |
| `cleanup3-wii-plus` | 1 | wii-remote-plus | linux.uhid.bluetooth | verified (acl restored 1, dolphin connections 1, driver probe 1, eeprom matches 4, removed 1, sdl evdev joysticks 1, sdl hidapi claims 0, typed uniq match 1) |
| `cleanup3-generic-dualsense` | 2 | dualsense | linux.uhid.usb | verified (evdev opens 3, generic binds 3, removed 3, sdl evdev opens 3, sdl hidapi opens 0, stock bind after restoration 1) |
| `cleanup3-generic-dualshock4` | 2 | dualshock4 | linux.uhid.usb | verified (evdev opens 3, generic binds 3, removed 3, sdl evdev opens 3, sdl hidapi opens 0, stock bind after restoration 1) |
| `cleanup3-generic-switch-pro` | 2 | switch-pro | linux.uhid.usb | verified (evdev opens 3, generic binds 3, removed 3, sdl evdev opens 3, sdl hidapi opens 0, stock bind after restoration 1) |
| `cleanup3-steam-switch-generic` | 2 | switch-pro | linux.uhid.usb | inconclusive (generic binds 1, listed 0, removed 1, steam owned hidraw opens 1, type 147 errors 2) |
| `cleanup3-steam-dualsense-gyro-usb` | 3 | dualsense | linux.uhid.usb | inconclusive (feature replies 7, matched gyro frames 1957, removed 1, returned neutral 1, screen moved 1) |
| `cleanup3-steam-dualsense-gyro-bluetooth` | 3 | dualsense | linux.uhid.bluetooth | inconclusive (feature replies 6, matched gyro frames 7021, removed 1, returned neutral 1, screen moved 1) |
| `cleanup3-ds4-version-usb` | 4 | dualshock4 | linux.uhid.usb | unavailable |
| `cleanup3-ds4-version-bluetooth` | 4 | dualshock4 | linux.uhid.bluetooth | unavailable |
