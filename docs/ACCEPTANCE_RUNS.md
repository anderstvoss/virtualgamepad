# Acceptance timing runs

Use the local Linux host with permission for `/dev/uinput` and `/dev/uhid`, the
usual workspace native libraries and optional SDL3 development files. This
runner installs nothing and never chooses another realization on failure.

```
cargo xtask acceptance --controller virtualgamepad.dualsense --realization linux.uinput --cycles 50 --concurrency 1 --out run.json
cargo xtask acceptance --controller virtualgamepad.dualsense --realization linux.uinput --cycles 50 --concurrency 4 --sdl --out concurrent.json
cargo xtask acceptance-diff run.json reference.json
```

Select a **compiled, constructible family/realization** from the
[controller support inventory](CONTROLLER_SUPPORT.md) and that family's
`acceptance/virtualgamepad.*.toml` manifest. Repeat N1 and N4 as appropriate
for each targeted family and both native HID and generic paths; the deliberately
refused `linux.dummy_hcd.usb-hid` target is not an acceptance-run candidate.
For `linux.uhid.bluetooth`, the kernel bus metadata does not establish real
radio discovery or pairing. In a fresh process the first cycle is cold;
subsequent cycles warm, and N sessions coexist before removal.
`--backend fake` produces explicitly synthetic observations for CI/development.
`--reference file` embeds a reference comparison without assigning a verdict.
`acceptance-diff` compares timing records side by side, or invokes the existing
SDL comparator for SDL observations. No universal timing threshold is set.

Alpha 2 kalux acceptance reports are **pinned candidate evidence**, not
universal guarantees: see [P5a USB host runs](ALPHA2_P5A_USB_HOST_ACCEPTANCE.md)
and [polish cleanup](ALPHA2_POLISH_CLEANUP.md). The feature-specific
per-function manifest grade must be read separately from the family's WIP
realization status.

TODO(alpha2-final): P6/P8/P10d final acceptance matrix and the #144 Steam rerun.

All timestamps are nanoseconds on one process monotonic clock. `api_returned`
is preparation/open complete, not consumer discovery. Node stages poll at 1 ms
with a two-second bound, matching creation-associated physical paths. Consumer
open is an actual nonblocking evdev/hidraw open. The runner refreshes the
creation-owned node inventory and retries absent or inaccessible nodes for up
to two seconds while it services the current controller and its peers. A
successful sample records that interval separately as
`observations.consumer_open.readiness_wait_ns`. The `consumer_open` stage
still measures creation to successful open, so its summary includes this wait.
For Wii, the timed consumer is the core evdev node. Opening Wii sensor or IR
companions can synchronously request HID replies from the servicing thread.
The initial `node_present` timestamp keeps its discovery meaning. The driver
comes from the owned node's sysfs ancestry; missing drivers carry a reason. SDL is optional and its
observation is retained; its stage measures probe completion as an upper bound.
The SDL stage waits for the selected backend's accessible, creation-owned node
independently of the discovery snapshot. Evdev uses the unique udev joystick
(or the exact Wii uinput core node). Bluetooth Wii explicitly uses the owned
hidraw node with Wii HIDAPI and vendor-page enumeration enabled.
The active SDL sweep drives buttons and available axes for Sony and Switch Pro,
plus motion on their UHID targets. It leaves Sony touch contacts inactive.
The bare Wii Remote sweeps core buttons and accelerometer, and its Bluetooth
HIDAPI probe requires accelerometer observations. The Wii uinput core does not
expose its separate accelerometer through SDL. Neither bare Remote has sticks
or MotionPlus gyro.
Earlier sessions continue servicing during a later session's observation waits.

The input script presses/releases declared face buttons, returning neutral;
other native functions require their per-function acceptance cases. First valid
neutral report is explicitly unmeasured until a family-specific consumer oracle
exists; commit success is not report delivery. These are honest missing cells,
not a promoted acceptance result. Identity reuse after removal is also not
inferred from fresh random identities. All sessions close twice to exercise
idempotence and then drop. Failed opens and missing disappearance remain raw
samples. Resource counts before/after cover fds, threads and class nodes; unrelated
host activity can change these counts, so inspect deltas before calling them leaks.

Switch Pro USB and Bluetooth UHID close continues servicing the protocol while
the Nintendo driver probes. The drain stops once the exact owned Nintendo HID
device publishes a registered input device, regardless of hidraw or evdev
children. It also stops if the HID device disappears, another driver takes
over, or the device stays unbound without host output for 100 ms. The
two-second userspace limit and timeout diagnostics still apply. The kernel's
subsequent UHID destroy may wait for its add worker.

Wii Remote Bluetooth UHID close and drop service the protocol until the
owned device disappears, a driver other than wiimote binds, or 100 ms pass
without a host output or pending write. The quiet window also applies before
bind. Wii initialization and extension hotplug can issue commands after the
driver binds and after the first input report. The drain is capped at two
seconds before UHID destroy and retains timeout or service errors in provider
diagnostics. Wii uinput does not use this drain.

JSON schema: `acceptance/schema/run-v1.schema.json`. The header records exact
workspace SHA/dirty flag, research revision, kernel/CPU/toolchain and available SDL
metadata. Probe source SHA is recorded; binary SHA and unobserved hints/backend
remain explicitly unmeasured. Do not replace missing values with guessed data.
Summaries group cold/warm per run (one family/realization/N), use nearest-rank
p50/p90/p99, population standard deviation and median absolute deviation. Summary
durations are relative to api_call, or close_call for removal. Failed/unobserved
stages stay missing; raw samples remain authoritative.

Review/sanitize local output before filing a research experiment: no real device
serials, raw captures or private host data. Virtual-host runs cannot be filed as
physical evidence. The current research schema lacks a dedicated virtual_host_run
kind; a reviewed research-format change is needed before publication in that
format. Keep unfiled output local and identify this limitation in #166.
