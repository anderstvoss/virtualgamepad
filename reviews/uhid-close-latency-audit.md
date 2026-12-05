# UHID close latency audit

This review combines two independent audits of the same question, run on the
same host from separate clones of `3a6169cb` (2026-12-04/05). Sections 1–4 are
the primary audit. Section 5 adds the second audit's repeat run and trace.
Follow-up for the rare multi-second stalls is
[#532](https://github.com/anderstvoss/virtualgamepad/issues/532).

2026-12-04 · virtualgamepad base `3a6169cb` · Linux `6.12.118+deb13-arm64`
· Rust/Cargo 1.95.0. One controller at a time on a virtual host with
ordinary-user access to `/dev/uhid`. Default family options, no audio sidecar,
no deliberate input, no dedicated userspace consumer or external output load.
Ten repetitions per operation and case probe repeatability on this host. They
do not estimate rare-event frequency across hosts.

## 1. Inventory

The `realizations` arrays in the [acceptance manifests](../acceptance/) list
these ten family/realization pairs. Driver names come from the sysfs
`driver` symlink of the HID device whose `HID_PHYS` matches the controller's
reported physical path, sampled after one second of servicing. The early
cases do not wait for sysfs or for a driver to bind.

| Family | Realization | Bound driver | Current UHID teardown |
|---|---|---|---|
| DualSense | `linux.uhid.usb` | `playstation` | Direct destroy |
| DualSense | `linux.uhid.bluetooth` | `playstation` | Direct destroy |
| DualShock 4 | `linux.uhid.usb` | `playstation` | Direct destroy |
| DualShock 4 | `linux.uhid.bluetooth` | `playstation` | Direct destroy |
| Steam Controller 2026 | `linux.uhid.usb` | `hid-generic` | Direct destroy |
| Switch Pro | `linux.uhid.usb` | `nintendo` | Drain Nintendo probe, then destroy |
| Switch Pro | `linux.uhid.bluetooth` | `nintendo` | Drain Nintendo probe, then destroy |
| Wii Remote | `linux.uhid.bluetooth` | `wiimote` | Drain Wii commands, then destroy |
| Xbox Series | `linux.uhid.bluetooth` | `microsoft` | Direct destroy |
| Xbox 360 | `linux.uhid.usb` | `hid-generic` | Direct destroy |

The public handle's explicit close calls family close. For the direct-close
families, scope exit reaches the same synchronous UHID destroy through
`gr_hid::Runtime::drop` and transport/provider cleanup. Switch Pro Drop
explicitly drains before the runtime drops. Wii Drop calls family close.
Both operations are timed separately throughout the audit.

The Switch Pro drain ends when Nintendo has registered input, a different
driver binds, the owned device disappears, or the path remains unbound
and quiet for 100 ms. Wii commands can follow bind, so the Wii drain uses
100 ms of quiet while pending or bound to wiimote. Both have a two-second
service limit before entering the synchronous provider destroy.
[Switch Pro policy](../crates/gr-curated-controllers/src/switch_pro/probe_drain.rs),
[Wii policy](../crates/gr-curated-controllers/src/wii_remote/controller.rs),
[shared loop](../crates/gr-curated-controllers/src/common/uhid_drain.rs),
[provider close](../crates/gr-provider-linux-uhid/src/lib.rs).

## 2. Measurement

From the clone root on an isolated UHID-capable Linux host:

```bash
set -o pipefail
mkdir -p target/close-latency
cargo test --locked --test uhid_close_latency -- --ignored --nocapture --exact uhid_close_latency 2>&1 | tee target/close-latency/measurement.log
```

`VG_CLOSE_LATENCY_RUNS=200` repeats each cell 200 times, which is what it
takes to see the rare tails in section 5. The test prints one `SUMMARY` line
per cell (runs, min, median, max, count at or above 1 s) after the raw CSV rows.

The [ignored integration test](../tests/uhid_close_latency.rs) creates a fresh
public controller handle for each sample. `immediate` enters teardown directly
after creation. `idle-5ms` sleeps for 5 ms with no service. `serviced-1s` calls
`service()` approximately every millisecond for at least one second and reads
the owned driver symlink before teardown. The intervals come from a monotonic
clock and cover only the API call or Drop. The table uses the arithmetic mean
of the two middle samples for the median and counts the 1 s threshold from
unrounded nanoseconds. The raw CSV rows in the test log include an approximate wall-clock end time for correlating a read-only
`/proc` sampler. Raw data is local to this clone.

The full run passed all 600 samples. The 200 serviced samples all reported
the driver listed above. One call took at least 1 s. The maximum across the
420 direct-destroy samples was 304.096 ms. All four baseline HID entries
were present afterward and there were no new entries. The harness also
checked for new virtual UHID HID entries after each sample.

| Pair | Case | Operation | Runs | Min (ms) | Median (ms) | Max (ms) | ≥1 s |
|---|---|---|---:|---:|---:|---:|---:|
| DualSense usb | immediate | close | 10 | 0.001 | 0.002 | 1.347 | 0 |
| DualSense usb | immediate | drop | 10 | 0.002 | 0.003 | 0.007 | 0 |
| DualSense usb | idle-5ms | close | 10 | 0.820 | 1.017 | 4.468 | 0 |
| DualSense usb | idle-5ms | drop | 10 | 0.935 | 1.016 | 1.671 | 0 |
| DualSense usb | serviced-1s | close | 10 | 103.894 | 181.798 | 260.854 | 0 |
| DualSense usb | serviced-1s | drop | 10 | 169.897 | 235.800 | 278.044 | 0 |
| DualSense bluetooth | immediate | close | 10 | 0.002 | 0.002 | 1.902 | 0 |
| DualSense bluetooth | immediate | drop | 10 | 0.003 | 0.003 | 0.004 | 0 |
| DualSense bluetooth | idle-5ms | close | 10 | 1.118 | 1.256 | 1.826 | 0 |
| DualSense bluetooth | idle-5ms | drop | 10 | 1.141 | 1.266 | 1.861 | 0 |
| DualSense bluetooth | serviced-1s | close | 10 | 185.718 | 208.539 | 232.287 | 0 |
| DualSense bluetooth | serviced-1s | drop | 10 | 204.867 | 232.533 | 304.096 | 0 |
| DualShock 4 usb | immediate | close | 10 | 0.002 | 0.003 | 1.855 | 0 |
| DualShock 4 usb | immediate | drop | 10 | 0.002 | 0.003 | 0.004 | 0 |
| DualShock 4 usb | idle-5ms | close | 10 | 1.025 | 1.192 | 1.512 | 0 |
| DualShock 4 usb | idle-5ms | drop | 10 | 0.986 | 1.169 | 1.301 | 0 |
| DualShock 4 usb | serviced-1s | close | 10 | 136.045 | 189.216 | 239.933 | 0 |
| DualShock 4 usb | serviced-1s | drop | 10 | 144.603 | 166.593 | 209.675 | 0 |
| DualShock 4 bluetooth | immediate | close | 10 | 0.001 | 0.002 | 213.082 | 0 |
| DualShock 4 bluetooth | immediate | drop | 10 | 0.002 | 0.003 | 142.796 | 0 |
| DualShock 4 bluetooth | idle-5ms | close | 10 | 164.888 | 192.175 | 214.144 | 0 |
| DualShock 4 bluetooth | idle-5ms | drop | 10 | 160.140 | 192.019 | 280.784 | 0 |
| DualShock 4 bluetooth | serviced-1s | close | 10 | 139.562 | 176.621 | 234.737 | 0 |
| DualShock 4 bluetooth | serviced-1s | drop | 10 | 151.819 | 195.358 | 245.590 | 0 |
| Steam Controller 2026 usb | immediate | close | 10 | 0.001 | 0.002 | 183.035 | 0 |
| Steam Controller 2026 usb | immediate | drop | 10 | 0.003 | 0.003 | 0.003 | 0 |
| Steam Controller 2026 usb | idle-5ms | close | 10 | 139.760 | 181.103 | 254.237 | 0 |
| Steam Controller 2026 usb | idle-5ms | drop | 10 | 164.065 | 211.410 | 237.308 | 0 |
| Steam Controller 2026 usb | serviced-1s | close | 10 | 131.574 | 192.995 | 247.097 | 0 |
| Steam Controller 2026 usb | serviced-1s | drop | 10 | 162.891 | 193.688 | 216.281 | 0 |
| Switch Pro usb | immediate | close | 10 | 170.051 | 206.434 | 6123.081 | 1 |
| Switch Pro usb | immediate | drop | 10 | 200.320 | 211.525 | 236.133 | 0 |
| Switch Pro usb | idle-5ms | close | 10 | 156.702 | 206.442 | 284.916 | 0 |
| Switch Pro usb | idle-5ms | drop | 10 | 175.017 | 199.509 | 250.954 | 0 |
| Switch Pro usb | serviced-1s | close | 10 | 92.826 | 114.974 | 187.373 | 0 |
| Switch Pro usb | serviced-1s | drop | 10 | 80.072 | 87.671 | 156.721 | 0 |
| Switch Pro bluetooth | immediate | close | 10 | 138.187 | 162.941 | 227.625 | 0 |
| Switch Pro bluetooth | immediate | drop | 10 | 115.307 | 176.977 | 217.750 | 0 |
| Switch Pro bluetooth | idle-5ms | close | 10 | 113.222 | 179.096 | 229.160 | 0 |
| Switch Pro bluetooth | idle-5ms | drop | 10 | 127.520 | 174.610 | 216.005 | 0 |
| Switch Pro bluetooth | serviced-1s | close | 10 | 81.292 | 310.443 | 335.591 | 0 |
| Switch Pro bluetooth | serviced-1s | drop | 10 | 311.664 | 331.246 | 347.591 | 0 |
| Wii Remote bluetooth | immediate | close | 10 | 363.770 | 377.739 | 394.792 | 0 |
| Wii Remote bluetooth | immediate | drop | 10 | 352.179 | 367.743 | 404.086 | 0 |
| Wii Remote bluetooth | idle-5ms | close | 10 | 346.661 | 373.661 | 419.024 | 0 |
| Wii Remote bluetooth | idle-5ms | drop | 10 | 350.681 | 375.859 | 410.230 | 0 |
| Wii Remote bluetooth | serviced-1s | close | 10 | 198.274 | 216.243 | 259.344 | 0 |
| Wii Remote bluetooth | serviced-1s | drop | 10 | 193.790 | 218.574 | 235.159 | 0 |
| Xbox Series bluetooth | immediate | close | 10 | 0.001 | 0.001 | 71.387 | 0 |
| Xbox Series bluetooth | immediate | drop | 10 | 0.002 | 0.003 | 87.697 | 0 |
| Xbox Series bluetooth | idle-5ms | close | 10 | 62.854 | 78.540 | 86.688 | 0 |
| Xbox Series bluetooth | idle-5ms | drop | 10 | 53.935 | 67.086 | 95.452 | 0 |
| Xbox Series bluetooth | serviced-1s | close | 10 | 47.456 | 65.006 | 74.943 | 0 |
| Xbox Series bluetooth | serviced-1s | drop | 10 | 50.059 | 63.448 | 87.084 | 0 |
| Xbox 360 usb | immediate | close | 10 | 0.001 | 0.002 | 0.004 | 0 |
| Xbox 360 usb | immediate | drop | 10 | 0.002 | 0.002 | 0.003 | 0 |
| Xbox 360 usb | idle-5ms | close | 10 | 26.705 | 44.610 | 51.062 | 0 |
| Xbox 360 usb | idle-5ms | drop | 10 | 37.761 | 46.731 | 59.643 | 0 |
| Xbox 360 usb | serviced-1s | close | 10 | 31.331 | 46.816 | 66.990 | 0 |
| Xbox 360 usb | serviced-1s | drop | 10 | 34.599 | 44.947 | 63.473 | 0 |

## 3. Mechanisms and evidence

The running kernel is the Debian build. Linked v6.12.118 stable sources
explain the paths, while the sysfs bindings, timings, pending events and
wait channels are observations from this host. `UHID_DESTROY` clears
`running` and wakes the UHID GET/SET report wait queue before synchronously
joining the device-add worker and removing the HID device. This releases a
raw-report waiter with an error. A driver waiting on its own protocol
completion is a different case. `O_NONBLOCK` does not remove the destroy
path's synchronous joins. [Linux UHID report wait and destroy](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/uhid.c#L180-L207)
and [destroy order](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/uhid.c#L576-L589).

**No-drain diagnostic.** A second, local-only probe created fresh handles,
waited 5 ms without service, duplicated the owned UHID fd, read queued
event types and report identifiers without replying, then timed writing
`UHID_DESTROY` directly. This bypasses only the curated pre-destroy drain
and sends the same kernel operation as the library. The diagnostic retained
the original handle until afterward, sampled the caller's `/proc` wait
channel on a helper thread, and ran three controls per pair. It also
sampled normal close after one second of service on separate handles.
The probe source and log were kept with the audit run, outside this
repository. The before and after HID snapshots matched.

| Diagnostic pair | First queued request with no service | Raw destroy range (3 runs) |
|---|---|---:|
| Switch Pro USB | Output `0x80 0x02`, USB handshake | 6.060–6.066 s |
| Switch Pro Bluetooth | Output `0x01` with device-info subcommand expected by the driver | 4.027–4.045 s |
| Wii Remote Bluetooth | Output `0x15`, status request | 8.246–8.284 s |
| DualSense USB | Feature GET `0x09`, pairing info | 1.119–1.886 ms |
| DualSense Bluetooth | Feature GET `0x09`, pairing info | 1.105–1.590 ms |
| DualShock 4 USB | Feature GET `0x12`, pairing info | 1.301–1.519 ms |
| DualShock 4 Bluetooth | Feature GET `0xa3`, firmware info | 121.117–144.930 ms |

**Switch Pro.** `hid-nintendo` waits during probe for matching *input*
replies to output commands. The diagnostic saw the caller in
`__flush_work` while the replies were withheld. USB starts with handshake
and has a fallback to device info. Bluetooth starts with device info.
The driver uses its own response wait queue and retry timeouts, so waking
UHID raw-report waiters does not wake this queue. The current close drain
services the Nintendo protocol, allowing USB `0x81` handshake responses
where applicable and `0x21` subcommand replies before destroy. Input
registration is a marker that probe exchanges have finished.

Serviced Bluetooth teardown also has a separate cost. The diagnostic
consistently observed about 250 ms in `__flush_workqueue` before
device-node and RCU teardown. This matches the removal path destroying
the rumble workqueue and joining a worker that can already be waiting up
to `HZ/4` for an input report as part of Bluetooth rate limiting. The
wait channel shows the join. It does not identify the worker's exact
instruction. The USB diagnostic primarily showed RCU waits in the
serviced case. [Nintendo waits and sends](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/hid-nintendo.c#L796-L916),
[rumble worker](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/hid-nintendo.c#L1769-L1840),
[probe and remove](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/hid-nintendo.c#L2688-L2758).

**Wii Remote.** The driver queued a status request, then spent seconds
in a work join when the diagnostic withheld replies. The driver's
post-bind initialization and hotplug work sends status and extension
register operations and waits for Wii input reports to complete them.
The Wii command completions each have their own one-second timeouts.
Removal calls `cancel_work_sync` on the init worker. The diagnostic also
sampled time in input unregister and RCU waits during raw destroy, so
the entire 8-second duration cannot be assigned to the first status
request. The normal drain services status/data/ACK traffic before
destroy and commonly finishes after its 100 ms quiet window plus
ordinary teardown. A quiet window is a heuristic over observed activity.
[Wii init, hotplug and removal](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/hid-wiimote-core.c),
[Wii completion timeouts](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/hid-wiimote.h#L345-L375).

**DualSense USB and Bluetooth, DualShock 4 USB.** The pending pairing GET
is a synchronous UHID raw request. In all nine diagnostic runs the raw
destroy woke it and returned within 2 ms. Pairing information is necessary
for these probes to finish, so an early destroy can end probe before
normal input registration. The serviced paths have registered input and
other device resources to remove, and their wait-channel samples include
`__wait_rcu_gp`. More servicing would not eliminate those teardown waits.

**DualShock 4 Bluetooth.** Its address can come from the UHID unique ID.
The first blocked feature is firmware info, and the driver tolerates
errors on firmware and calibration reads. Waking the pending raw GET
can therefore let probe finish during teardown. The unserviced diagnostic
showed ordinary RCU waits and 121–145 ms raw destroy, close to the
serviced case. This explains why its 5 ms unserviced path looks unlike
DualShock 4 USB. [PlayStation feature requests and initialization](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/hid-playstation.c).

**Steam Controller 2026 USB and Xbox 360 USB.** `hid-generic` parses the
descriptor and starts HID on this host without a controller-specific
handshake. Immediate close can cancel the add worker before it runs.
With the device present, the wait sampler saw RCU waits during unregister
for both pairs. The separate Steam and Xbox 360 elapsed times do not imply a common fixed
cost for generic HID. [Generic driver probe](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/hid-generic.c#L59-L71).

**Xbox Series Bluetooth.** The stock `microsoft` driver parses the
descriptor, starts HID and initializes force feedback. It has no
comparable device-response gate in that probe. Its removal path stops
HID and joins force-feedback work. The measured neutral lifecycle
does not exercise a competing output client. The wait sampler saw RCU
waits in the serviced case. [Microsoft probe and remove](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/hid-microsoft.c#L355-L414).

**Rare stalls with the drains enabled.** The final run caught a 6.123 s
immediate Switch Pro USB close. The caller was in `__flush_work` by about
32 ms and stayed there throughout the sampled interval. The first full
run caught a 6.084 s
immediate Switch Pro USB Drop and an 8.275 s immediate Wii Remote close.
On Switch Pro the periodic observer repeatedly saw `__flush_work` during
the stall. On Wii it saw `__flush_work` by about 6.5 ms, followed by input
unregister and RCU waits. These are consistent with the separate no-reply
controls. The preliminary run also saw a 4.038 s immediate Switch Pro
Bluetooth close and an 8.247 s immediate Wii close. These runs are separate
from the final table. The current opt-ins reduce typical early latency
and leave an early
multi-second tail. The wait channels alone leave the exact exit condition
and pending command in those stock outliers unresolved.

A further local-only diagnostic timed the actual writes to `/dev/uhid`
during 30 immediate teardowns per Nintendo path through the normal API. Two Switch Pro
Bluetooth closes took about 4.03 s. In both, the successful four-byte
`UHID_DESTROY` write accounted for virtually the entire elapsed time.
The probe reproduced no ≥1 s Wii Remote or Switch Pro USB call in those
30 attempts per pair. This isolates the Bluetooth tail to the kernel
write. The early drain exit condition remains unresolved
([#532](https://github.com/anderstvoss/virtualgamepad/issues/532)).

## 4. Design recommendation

| Option | Caller latency and worst case | Benefits, complexity and tests |
|---|---|---|
| 1. Leave current policies as-is | No new latency. This preserves the measured fast direct closes, and also the multi-second tails under the existing opt-ins. No firm caller bound. | No API or implementation change. Existing regression tests cover known cases, but a new driver can reintroduce a teardown wait without a review rule or binding coverage. |
| 2. Per-realization opt-in with a documented rule | No added delay for direct-close families. The selected paths spend time servicing replies and may wait for quiescence. The existing userspace allowance can consume up to two seconds, followed by the kernel's potentially longer synchronous join. | Reuse the current shared loop. Driver-specific response handling and completion criteria require targeted regressions and live binding coverage. Preserve current close and Drop contracts. |
| 3. Drain every UHID realization | A fixed window charges every close, including immediate destroys currently measured in microseconds. A 100 ms window would be material for Xbox 360 and would not bound the kernel wait. An activity-aware universal drain still needs a decision about how long to wait for a device that has yet to appear. | Uniform policy might catch new startup exchanges. A generic driver check cannot recognize all protocol completions or later Wii-like work. Broad testing across buses, drivers, cold binds and device disappearance. No required API change, but close behavior changes across the board. |
| 4. Add an asynchronous close option | Queueing can bound the latency of initiating close on a caller thread if the queue itself is bounded and nonblocking. Removal and final join still have the same kernel tail. Synchronous close remains available. | Useful for latency-sensitive loops. Needs ownership transfer, completion and diagnostics, explicit behavior for recreation and process shutdown, and defined queue saturation. Test simultaneous close, Drop, reopen, failure and shutdown. Silently making existing Drop or close background work would change when users can rely on device removal. |

A complementary long-term option is to make the affected kernel driver
cancel its own protocol wait when the HID transport is going away. That
could shorten the actual cleanup, including for other UHID applications.
It would need kernel-side lifetime and cancellation tests and a supported
kernel rollout. Existing kernels would still need the library policy.

**Keep synchronous close and use a per-realization opt-in to shared drain
machinery.** Opt in when the supported bound driver can make teardown join
work that waits for a personality response after the last service cycle, and
the UHID destroy wakeup cannot complete that wait. Require a controlled
early-close contrast and a driver completion or bounded quiet rule. Check
startup and the driver's post-bind work separately. Continue this family's
normal acknowledgements and input replies on the closing handle, report a
drain timeout separately from destroy latency, and call destroy exactly
once. Cover the triggering request and cleanup with a deterministic
fake-provider test. Exercise immediate, unserviced and serviced close and
Drop live with a kernel that actually binds the expected driver.

A raw GET/SET wait that destroy reliably aborts does not by itself meet that
rule. Capture end-to-end latency even when the local drain finishes within
budget. Investigate the Wii tail before expanding its drain window. A longer
quiet wait adds cost on ordinary closes and could miss an unrelated source
of the stall.

### Checklist for a new UHID family

1. Read the bound driver from sysfs on each supported kernel. Do not infer it
   from the family name.
2. Run a no-reply control: create, leave the driver's first requests
   unanswered, time `UHID_DESTROY`. Under about 300 ms means destroy releases
   the wait, so no drain is needed.
3. If the control blocks, find the driver's request/response exchange
   (output report answered by an input report, with a driver-owned timeout).
   Opt in to `common/uhid_drain.rs` with a completion rule for that exchange,
   and add a fake-provider regression test for it.
4. Add the pair to `tests/uhid_close_latency.rs` and confirm no close at or
   above 1 s with `VG_CLOSE_LATENCY_RUNS=200`.

Folding this harness into the #166 per-controller timing work would make
step 4 routine.

**Revisit the policy** if several unrelated drivers exhibit the same fixable
wait and can share a reliable completion predicate with effectively zero
cost on idle devices. If applications require a hard caller-thread deadline,
an opt-in asynchronous close with observable completion is the relevant
API change even if it cannot limit kernel cleanup time. If new supported
kernels remove the protocol dependency and the no-drain control stays within
the project's latency budget, re-evaluate existing opt-ins.

| Planned family | Rule applied to planned realizations |
|---|---|
| Joy-Con L/R (#297) | Expect a drain on each Bluetooth UHID half when `hid-nintendo` binds. The driver uses the same command/response wait machinery as Switch Pro, with half-specific device info and initialization. Test each PID and its completion point. [Plan](../docs/plans/pre-controller-buildout/18-joycon-package.md) |
| Wii U Pro (#361) | Expect a drain for Bluetooth UHID with `wiimote`. Its detection uses status, extension init and extension-ID register replies. The post-bind worker is joined at removal. Confirm the sequence and quiescence with the Pro personality. [Plan](../docs/plans/pre-controller-buildout/21-wii-u-pro-package.md) |
| Switch 2 Pro (#171) | No planned UHID drain. Uinput needs none, and the faithful target needs composite USB HID plus USB bulk, outside current UHID. Audit cancellation of the bulk command path on its eventual provider. [Plan](../docs/plans/pre-controller-buildout/20-switch2-pro-package.md) |
| Switch 2 Joy-Con L/R (#362) | No planned UHID drain for either half. The planned faithful path requires the same USB bulk topology and has no demonstrated native Bluetooth UHID binding. Assess each native USB transport independently. [Plan](../docs/plans/pre-controller-buildout/25-switch2-joycon-package.md) |
| DualSense Edge (#170) | No initial drain expected for USB or Bluetooth UHID because v6.12.118 matches both Edge buses and shares the DualSense probe with its UHID raw feature GETs. Verify with the eventual Edge personality and check removal work before making that decision final. [Plan](../docs/plans/pre-controller-buildout/19-dualsense-edge-package.md), [driver matches](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/hid-playstation.c#L2795-L2802) |

The Steam Controller 2026 result applies to this host's binding. Linux 7.3
has a documented `hid-steam` binding for this device. Its raw feature
GET/SET path changes the probe. Removal destroys a layered client HID
device, joins connection work and unregisters input.
The lizard-mode and client-open workloads can also differ.
Retest the three lifecycle cases there and add a case with a normal hidraw
consumer that opens and closes the device. Confirm which waits destroy itself
releases before opting in. Driver matching, initialization, timers, workqueue
cancellation and kernel grace periods can all change across kernel releases
and host configurations. The Wii driver may fail to bind on hosts where its
allocation fails. Xbox Series can bind xpadneo instead of `microsoft`.
Those are different lifecycle observations. [Wii allocation caveat](../docs/WII_REMOTE.md#known-limitation--hid-wiimote-allocation-failure),
[Xbox Series driver notes](../docs/XBOX_SERIES.md#known-limitation-xpadneo-xbox-360-hidapi-routing),
[Repository 7.3 evidence](../docs/STEAM_CONTROLLER_2026.md),
[hid-steam source at the documented 7.3 snapshot](https://github.com/torvalds/linux/blob/cee9395acd8043be0644b25c34bfa86623f2b935/drivers/hid/hid-steam.c).

### Open questions and limits

- The early-close exit condition was investigated in section 6. Kernel stack
  and tracefs reads were denied and the kernel log was restricted for this
  user.
- Re-run with late Wii extension changes, actual open hidraw/evdev clients,
  simultaneous controllers and a kernel that binds Steam Controller 2026
  to `hid-steam`. The current test measures a neutral, single-device
  lifecycle on one kernel and has no physical-controller comparison.
- Treat the table maxima as observed times, with no upper-bound guarantee.
  The final run, first full run and preliminary run are separate samples.
  The early benchmark does not wait for live binding and can legitimately cancel a
  probe before a driver becomes visible.

### Validation on the audit host

The final live run passed in 283.59 s. `cargo fmt --all -- --check`,
`cargo check --locked --workspace --all-targets --all-features`,
`cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`
and `gitleaks detect` passed. The post-test HID listing matched the baseline.
Workspace tests report the live harness as ignored. Don't point `TMPDIR`
inside the checkout when running them: two Wii EEPROM tests use the temp
directory and the save guard rejects destinations inside any Git checkout.

## 5. Second audit: repeat run and trace

The second audit used its own harness with the same three cases (its
`settle` case is the same 5 ms idle wait). Its official 10-run matrix agreed
with section 2 in shape and caught one 4.021 s Switch Pro Bluetooth close.
Absolute medians drifted about 2× between its sessions, so compare shapes,
not milliseconds, across runs.

It then repeated `immediate` and `settle` 200 times per pair and operation:

| Pair | Immediate median / max (ms) | Immediate ≥1 s (close/drop) | 5 ms idle ≥1 s |
|---|---:|---:|---:|
| Switch Pro usb | 238.1 / 6089.9 | 4 / 1 | 0 / 0 |
| Switch Pro bluetooth | 205.0 / 4047.4 | 2 / 4 | 0 / 0 |
| Wii Remote bluetooth | 718.4 / 8405.4 | 2 / 3 | 0 / 0 |
| other seven pairs | ≤ 309.9 max | 0 / 0 | 0 / 0 |

- Pooled tail rate: 20 of 4,400 immediate closes (0.45%), all on the three
  Nintendo pairs. 0 of 4,000 closes after the 5 ms idle wait.
- Tail lengths cluster at about 6.07–6.10 s (Switch Pro USB), 4.03–4.09 s
  (Switch Pro Bluetooth) and 8.31–8.41 s (Wii), matching the no-reply
  controls in section 3.
- While a ~6.1 s close was in progress, the closing thread sampled as
  `state=D` in the `write` syscall, with wait channels in `__flush_work`,
  `__input_unregister_device`, `devtmpfs_delete_node`, `kthread_stop` and
  `__wait_rcu_gp`. The drains are capped at 2 s and the tails exceed that, so
  the excess is inside the synchronous `UHID_DESTROY` write.
- The 5 ms idle result suggests the tails come from destroying before the
  driver's first exchange has started or been seen by the drain. It does not
  isolate which condition matters.

The second audit proposed a uniform pre-destroy quiesce (wait up to 250 ms
for the device to be absent or driver-bound) for every family. This review
does not adopt it: it adds latency to seven families that never stalled,
and the no-reply controls point to a fix inside the two Nintendo drains
([#532](https://github.com/anderstvoss/virtualgamepad/issues/532)).

## 6. Provisional driver links and early close (#532)

An instrumented immediate-close sweep on the same arm64 VM started from
`5569dda1`. In the captured multi-second stalls with a recorded drain
outcome, the owned HID device was visible with a `hid-generic` driver link
and the drain exited immediately. The UHID event queue was empty at the
poll directly before destroy. The events read from the same fd after
destroy included Nintendo's first unanswered requests. Linux publishes the
driver symlink before calling probe. The HID bus initially matches generic
HID by ID, and the probe then rejects generic HID when a special driver
matches. The synchronous destroy joins the add worker as it moves on to
that special driver. [Driver probe order](https://github.com/gregkh/linux/blob/v6.12.118/drivers/base/dd.c#L698-L724),
[HID probe match](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/hid-core.c#L2737-L2764),
[generic HID match](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/hid-generic.c#L38-L59),
[UHID destroy](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/uhid.c#L576-L589).

| Pair | First unanswered output recovered after destroy |
|---|---|
| Switch Pro USB | `0x80 0x02` handshake, followed by retries and `0x01/0x02` device info |
| Switch Pro Bluetooth | `0x01/0x02` device info and its retry |
| Wii Remote Bluetooth | `0x15` status, followed by LED, reporting-mode, status and extension-register reports |

Switch Pro now requires input registration before treating a driver link
as complete. Wii uses the same evidence for a fallback driver and keeps
servicing the Wiimote driver's post-bind commands through the existing
100 ms quiet window. A provisional link without input remains active.
The two-second drain cap and synchronous removal contract stay in place.
Deterministic tests exercise the provisional link, the subsequent
specialized driver's first command and its reply before exactly one destroy.

One early Wii close in the baseline probe showed a separate sequence. The
drain had already served a visible `wiimote` through its quiet window
(293.558 ms). The queue was empty before destroy, which took 1046.138 ms
and left an unanswered `0x15` status plus `0x11` LED output. The status
report alone does not identify its producer. A Wii battery capacity read
also sends `0x15` and waits for its own completion. A quiet window cannot
exclude a future request from a kernel worker or a concurrent consumer.
[Wii battery capacity callback](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/hid-wiimote-modules.c#L194-L232).

The immediate-only instrumented sweeps used 200 samples per operation and
pair. Values are baseline → patched in ms.

| Pair | Operation | Median | Max | ≥1 s |
|---|---|---:|---:|---:|
| Switch Pro USB | Close | 126.104 → 127.111 | 6088.749 → 151.960 | 3 → 0 |
| Switch Pro USB | Drop | 126.305 → 146.588 | 6085.879 → 308.324 | 5 → 0 |
| Switch Pro Bluetooth | Close | 115.900 → 146.446 | 4051.321 → 195.838 | 5 → 0 |
| Switch Pro Bluetooth | Drop | 116.738 → 123.697 | 4049.595 → 187.131 | 6 → 0 |
| Wii Remote Bluetooth | Close | 379.951 → 380.072 | 8270.942 → 427.962 | 3 → 0 |
| Wii Remote Bluetooth | Drop | 379.855 → 383.450 | 8279.566 → 433.035 | 1 → 0 |

The first baseline sweep captured the raw destroy timing and queue for
Switch Pro Drop, but its drain outcome hook covered explicit close only.
The patched sweep recorded outcomes for both operations.

### Same-host comparison

The stock harness ran 200 samples per pair, case and operation
on the same VM before and after the fix. Medians below are baseline
→ patched in ms. The final column pools all three cases.

| Pair | Immediate close | Immediate Drop | 5 ms idle close | 5 ms idle Drop | 1 s serviced close | 1 s serviced Drop | ≥1 s samples |
|---|---:|---:|---:|---:|---:|---:|---:|
| Switch Pro usb | 128.437 → 297.062 | 128.235 → 297.747 | 127.721 → 304.377 | 127.055 → 304.465 | 99.732 → 150.905 | 149.967 → 153.339 | 8 → 0 |
| Switch Pro bluetooth | 236.276 → 257.045 | 233.153 → 252.534 | 234.029 → 264.446 | 242.327 → 255.020 | 155.253 → 149.429 | 161.605 → 151.690 | 8 → 0 |
| Wii Remote bluetooth | 824.585 → 839.112 | 823.409 → 833.050 | 831.774 → 842.258 | 805.014 → 848.940 | 230.143 → 371.485 | 298.192 → 378.940 | 18 → 26 |

The largest increase among all 40 idle and serviced medians was
177.410 ms (Switch Pro usb idle-5ms drop).
These are end-to-end comparisons across successive runs. The
direct-close families use the same close code in both revisions.
The before and after HID device listings matched the host baseline.

Switch Pro met the one-second target in both transports. Wii Remote still
had 26 samples at or above one second, all in the immediate and 5 ms idle
cases. Its longest close or Drop fell from 8371.875 ms to 3477.933 ms.
The stock harness measures total time, so it does not identify the producer
of the Wii requests or the exact reason for each of those tails.

Four interleaved instrumented runs with 12 samples per cell (baseline,
patched, patched, baseline) separated userspace drain from kernel destroy.
Switch Pro USB idle drain medians stayed within 42.600–47.611 ms, and
serviced Wii drain medians stayed within 101.000–101.875 ms. That supports
between-run timing variation as the explanation for the larger stock
matrix shifts. The second baseline run also recorded a terminal
`hid-generic` exit on each Switch Pro Drop path, followed by the same
unanswered startup reports. The interleaved runs reproduced no Wii tail.

## 7. Wii Remote status requests during destroy (#532)

A local Wii-only probe built from `c983afff` ran 800 immediate and 5 ms
idle close/Drop samples on arm64 Linux 6.12.118+deb13-arm64 with UPower
active. The stock harness timings in section 6 are a separate comparison.
The probe timestamped output reads and destroy on the monotonic clock.
Inotify recorded opens and completed reads of the virtual battery
`capacity` attribute. It does not report the reader's PID.

| Case | Operation | Samples | Median (ms) | Max (ms) | ≥1 s |
|---|---|---:|---:|---:|---:|
| Immediate | Close | 200 | 419.517 | 479.249 | 0 |
| Immediate | Drop | 200 | 415.760 | 475.920 | 0 |
| 5 ms idle | Close | 200 | 521.595 | 4287.279 | 5 |
| 5 ms idle | Drop | 200 | 528.055 | 614.784 | 0 |

All five stalls exited through the existing quiet rule with a visible
`wiimote`. The queue was empty at the last poll before destroy. Four
destroy writes took 1035–1114 ms and left an unanswered `0x15` status
request. Capacity-open notifications arrived 9–75 ms after destroy began, and
read notifications arrived within 10 ms of its return. The fifth destroy took 4120 ms and
left three status requests as well as reporting-mode, IR and LED
commands. The first observed capacity open in that sample occurred more
than two seconds into destroy. The trace leaves the producer of its first
status request unresolved. Across the 800 samples the largest interval
between consecutive served outputs was 76.068 ms. Those observed
intervals describe the traffic that reached the drain before it exited.

In a controlled experiment, an unprivileged reader opened the synthetic
Wii battery's capacity attribute after the normal drain. The destination
was the owned controller on an isolated host. In eight samples, the
queued status request was withheld at destroy. Destroy took
1001.625–1031.944 ms and left the same status and LED reports in the
queue. In eight reply controls, a matching status reply completed the
capacity read before destroy. Destroy then took 123.143–160.092 ms and
every close or Drop finished below one second. Both experiments restored
the HID device baseline. This establishes a battery-read mechanism for
the short tail. The spontaneous readers and the producer of the longer tail remain
unidentified in this run, which lacked producer stacks.

Any process can start a capacity read after the drain's last poll. A
longer quiet interval adds time to ordinary Wii closes and moves that
boundary. While destroy holds the UHID device lock, other readers and
writers wait behind it. Destroy also clears the running flag before it
joins kernel work, so a subsequent input reply fails. Driver-side
cancellation on removal could release the command wait while preserving
synchronous teardown and would require a kernel change. [Battery callback](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/hid-wiimote-modules.c#L194-L232),
[UHID destroy and input](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/uhid.c#L576-L612),
[UHID write locking](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/uhid.c#L720-L780).

### Interleaved UPower comparison

The operator ran four Wii-only phases with UPower active, masked, masked
and restored. Kernel function tracing recorded the `wiimote_queue` call
stacks. While UPower was masked, the trace still recorded capacity calls
from udev workers and the kernel's `power_supply_changed_work`. Disabling
UPower removes its own calls and leaves other producers active.

One Drop with UPower masked took 1420.405 ms. The quiet drain completed
and the queue was empty at its last poll. During the 1134.580 ms destroy
write, `systemd-logind` reached `wiimod_ir_open` through `evdev_open`
and queued an IR1 command 9.971 ms after destroy began. The unread
queue contained `0x13 0x06` and the teardown LED command. The IR open
callback waits for a protocol acknowledgment with the same one-second
kernel timeout. This is a second externally triggered path that can race
with synchronous destroy. [Wii IR enable and open](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/hid-wiimote-modules.c#L637-L665),
[Wii IR open callback](https://github.com/gregkh/linux/blob/v6.12.118/drivers/hid/hid-wiimote-modules.c#L719-L730).

Each phase ran 200 samples per case and operation. The two active phases
recorded 0/1600 samples at or above one second. The masked phases
recorded 1/1600, the IR open above. Each phase recorded 1600 udev and
800 kernel-worker capacity callbacks. Each active phase also recorded
1600 UPower callbacks. No battery callback was traced within a destroy
interval in these four phases. The earlier natural battery-associated
stalls and the controlled capacity test are separate observations.

Idle Drop median latency rose from 430.171 to 560.308 ms between the
two active phases. The corresponding drain medians rose from 315.234
to 400.308 ms, and destroy medians rose from 114.596 to 156.311 ms.
This shows timing drift within one service configuration. The
comparison isolates request producers more reliably than it estimates
the timing cost of UPower. All four HID listings returned to baseline,
and UPower was restored.
