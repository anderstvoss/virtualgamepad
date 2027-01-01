# Steam controller tester harness

This Linux acceptance harness pairs one committed virtual controller stimulus
with Steam tester frames. It records input observations, typed host-output
summaries and device removal. It is an opt-in local host tool.

## Run a row

Use an English Steam UI, an active Steam Settings window on the Controller
page and a single, authorized local session. Disconnect other controllers and
close competing controller consumers. The host needs an accessible
`/dev/uinput` or `/dev/uhid`, depending on the row. Prepare privileged driver
and seat changes outside the harness.

```sh
cargo build --locked -p xtask
mkdir -p target/steam-e2e
cc -O2 -Wall -Wextra -Werror scripts/steam-e2e/xtest.c \
  $(pkg-config --cflags --libs x11 xtst) -o target/steam-e2e/xtest
(cd scripts/steam-e2e && python3 -m unittest discover -s tests)
python3 scripts/steam-e2e/harness.py smoke --steam-build YOUR_BUILD --allow-pointer
```

`--activate-steam` allows one explicitly authorized startup activation.
The driver follows the verified Settings → Controller Layout transition and
stops on other focus changes. Use `--manual-navigation` to open Details and
Begin Test yourself while the harness waits for the verified tester window.

Use `--await-ready` to create and verify the controller with the pointer idle.
After typing `ready`, bring Steam Settings to the foreground and leave the
pointer inside it. The harness samples focus and pointer ownership every
100 ms and requires one uninterrupted second before moving the pointer.
It repeats the check across navigation handoffs.

Use `rows.json` for row IDs. `--resume` skips a completed row after checking
for leftover devices. Each attempt receives a new directory. A report preview
reads those records without posting anywhere.

```sh
python3 scripts/steam-e2e/harness.py --report
```

Grant desktop control before enabling `--allow-pointer`. The helper checks
both the active window and the top-level window under the settled pointer
before a click. Details needs a receipt showing Begin Test in Steam Settings.
Begin Test needs a receipt showing the separate Controller Layout window.
The harness re-reads the label and tries once more if the receipt is missing.
If that fails, it waits with the pointer idle while the operator performs
only the named step. Read the attempts in `navigation.jsonl`. Type `pause` on stdin to drain
queued actions. Use `--start-paused` before an operator handoff. Only
`done` releases the pause. An interrupted row may need
to be rerun. For an independent kill switch, create `target/steam-e2e/STOP`
from another terminal. Remove it explicitly before starting a new run.

Navigation screenshots use ImageMagick on X11 and Xwayland windows.
Short taps use a persistent X11 capture helper so the first frame can arrive
before the stimulus and subsequent frames can overlap it. KDE's
active-window screenshot client is a fallback when X window capture fails
on a KDE Wayland session. Pointer targeting still requires an X window the
helper can verify. Tesseract uses the `eng` model and exact labels. Rows that record host IDs use the existing SDL diagnostic probe,
built with `cc -O2 -std=c11 -D_POSIX_C_SOURCE=200809L scripts/sdl3-gamepad-probe.c $(pkg-config --cflags --libs sdl3) -o target/steam-e2e/sdl-probe`.
Selected UHID rows use optional GDB instrumentation to read the internal drop counter
from a debug build. That instrumentation reports the count only. The
public root diagnostics do not export the count.

## Prime a stable Steam controller identity

Steam build `1794536281` can omit a newly seen DualSense, DualShock 4, or
Switch Pro from Connected Controllers and log a type-147 decoding error.
One five-second connection and disconnect let Steam create the basic gyro
record. Reusing that identity let the affected pads list in a bad launch.
See [the investigation](https://github.com/anderstvoss/virtualgamepad/issues/511).

The affected native HID rows keep private identities by row under
`target/steam-e2e/identities/`. With Steam running, prime a new row once:

```sh
python3 scripts/steam-e2e/harness.py dualsense-bt --steam-build YOUR_BUILD --prime-identity
```

Priming connects the device at default idle for five seconds and waits for
cleanup. Then run the row normally with the same scratch directory. Use the
listing preflight at 3 and 15 seconds and require zero new type-147 errors.
If priming and reconnecting fails, relaunch Steam normally and repeat the
preflight. Keep the identity files private.

The `dualsense-usb`, `dualshock4-usb`, and `dualshock4-bt` rows check
listing without entering Steam's input tester. Bring the Controller page
to the foreground before running them, and review both saved frames.

## Review a row

Before each stimulus the target region must match the initial tester
neutral for two consecutive frames. Review a highlight that starts after
release from the burst and confirm the correct glyph lit and cleared. Save
`verified (delayed)` with the measured delay relative to release.

Each step in `result.json` references its neutral, candidate active and
release frames when available. Tap steps also reference the entire burst
with monotonic timestamps, the largest interval and whether it exceeded the
tap duration. Read the full neutral and active frames and the corresponding
crops. Use the burst to select another active frame if the candidate is a
transition frame or a change outside the intended control. Pixel and OCR
fields are secondary checks.

The harness isolates each control during calibration and proposes a region
from the changed pixels. Review the full frames and crops referenced in
`calibration.json`. Set a region's `review` to `confirmed` only after checking
that it covers the intended control. Pass that map with `--calibration-map`
to reuse confirmed entries with the same controller family, Steam-displayed
identity, build and tester size. A missing or unconfirmed region is calibrated again.

Record reviewed outcomes in a local `review.json` beside `result.json`, keyed
by step ID. Each entry has a `verdict`, a one-line `reason`, and optionally
an `active` filename when a different burst frame was chosen. Report previews
use the reviewed outcome when present. Use `--quick-triggers` for 0/100/0 on
each trigger, or `--non-triggers-only` to omit the trigger sweep.

## Known limits

- Short taps can still fall between frames, especially when capture falls
  back to ImageMagick or KDE. A retained burst also needs a visible active
  frame before a verdict can be verified.
- Trigger measurement needs the labeled numeric tester fields and a readable
  neutral zero. Check the endpoints in the retained full and cropped frames.
- A typed output journal observation proves accepted host intent. It gives
  no evidence of physical motor movement. Switch Pro's encoded motor-word
  changes do not yet yield a reliable pulse/stop classification in this tool.
- Capture files and detailed attempt records remain in the ignored output
  directory. Share only a reviewed summary. The harness neither posts
  issue comments nor changes Steam settings or privileged host configuration.
