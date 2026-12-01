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
cc -Wall -Wextra -Werror scripts/steam-e2e/xtest.c \
  $(pkg-config --cflags --libs x11 xtst) -o target/steam-e2e/xtest
(cd scripts/steam-e2e && python3 -m unittest discover -s tests)
python3 scripts/steam-e2e/harness.py smoke --steam-build YOUR_BUILD --allow-pointer
```

`--activate-steam` allows one explicitly authorized startup activation.
The driver follows the verified Settings → Controller Layout transition and
stops on other focus changes. Use `--manual-navigation` to open Details and
Begin Test yourself while the harness waits for the verified tester window.

Use `rows.json` for row IDs. `--resume` skips a completed row after checking
for leftover devices. Each attempt receives a new directory. A report preview
reads those records without posting anywhere.

```sh
python3 scripts/steam-e2e/harness.py --report
```

Grant desktop control before enabling `--allow-pointer`. The helper checks
the active window immediately before each action. The harness stops on a
lost window or an unverified transition. Type `pause` on stdin to drain
queued actions. Use `--start-paused` before an operator handoff. Only
`done` releases the pause. An interrupted row may need
to be rerun. For an independent kill switch, create `target/steam-e2e/STOP`
from another terminal. Remove it explicitly before starting a new run.

The screenshot capture uses ImageMagick on X11 and Xwayland windows. KDE's
active-window screenshot client is a fallback when X window capture fails
on a KDE Wayland session. Pointer targeting still requires an X window the
helper can verify. Tesseract uses the `eng` model and exact labels. Selected
UHID rows use optional GDB instrumentation to read the internal drop counter
from a debug build. That instrumentation reports the count only. The
public root diagnostics do not export the count.

## Known limits and next improvements

- Steam builds and layouts change. Each row calibrates against its current
  window size. An unreadable or ambiguous label produces an inconclusive
  result. Inspect ambiguous glyph highlights directly before making a claim
  about their identity.
- Short button taps can fall between screenshots. The harness records when
  it cannot establish two stable frames. Faster window capture and a
  separately verified layout map would improve coverage.
- Trigger measurement needs the labeled numeric tester fields and a readable
  neutral zero. Stick direction measurement needs a separable marker. A changed region by itself cannot
  prove which control Steam recognized.
- A typed output journal observation proves accepted host intent. It gives
  no evidence of physical motor movement. Switch Pro's encoded motor-word
  changes do not yet yield a reliable pulse/stop classification in this tool.
- Capture files and detailed attempt records remain in the ignored output
  directory. Share only a reviewed summary. The harness neither posts
  issue comments nor changes Steam settings or privileged host configuration.
