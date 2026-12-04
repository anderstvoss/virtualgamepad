"""Steam window discovery, guarded XTest input and exact English OCR."""
from collections import deque
from dataclasses import dataclass
from datetime import datetime, timezone
import csv
import io
import json
import os
from pathlib import Path
import re
import select
import subprocess
import tempfile
import threading
import time

from vision import Frame, Rect, Uncertain, numeric_value


def run(args, data=None, env=None):
    try:
        return subprocess.run(args, input=data, capture_output=True, check=True, timeout=8, env=env).stdout
    except subprocess.TimeoutExpired as error:
        raise Uncertain(f"{args[0]} exceeded its capture or OCR deadline") from error
    except subprocess.CalledProcessError as error:
        raise Uncertain(f"{args[0]} exited {error.returncode}") from error
    except OSError as error:
        raise Uncertain(f"{args[0]} could not start") from error


@dataclass(frozen=True)
class Window:
    id: str
    title: str


class Gate:
    def __init__(self, stop):
        self.stop = stop
        self.paused = False
        self.pending = deque()
        self.lock = threading.Lock()

    def pause(self):
        with self.lock:
            self.paused = True
            self.pending.clear()

    def input(self, command):
        if command == "pause":
            self.pause()
        elif command == "done":
            with self.lock:
                self.paused = False

    def ready(self):
        with self.lock:
            return not self.paused and not self.stop.exists()

    def send(self, action, dispatch):
        with self.lock:
            if self.paused or self.stop.exists():
                self.pending.clear()
                return False
            self.pending.append(action)
            dispatch(self.pending.popleft())
        return True


def stable_foreground(check, alive, timeout, clock=time.monotonic, sleep=time.sleep):
    deadline = clock() + timeout
    since = None
    while alive() and clock() < deadline:
        matches = check()
        now = clock()
        if not matches:
            since = None
        elif since is None:
            since = now
        elif now - since >= 1.0:
            return round((now - since) * 1000)
        sleep(.1)
    raise Uncertain("Steam Settings was not continuously foreground under the pointer for one second")


def window_ids(property_name):
    result = run(["xprop", "-root", property_name]).decode()
    return re.findall(r"0x[0-9a-f]+", result)


def steam_windows():
    windows = []
    for wid in window_ids("_NET_CLIENT_LIST"):
        result = run(["xprop", "-id", wid, "WM_CLASS", "_NET_WM_NAME"]).decode()
        if not re.search(r'WM_CLASS.*"(?:steam|steamwebhelper)"', result, re.IGNORECASE):
            continue
        title = re.search(r'_NET_WM_NAME\(.*\) = "([^"]+)"', result)
        if title and re.fullmatch(r"Steam Settings|Controller Layout(?: - .+)?", title[1]):
            windows.append(Window(wid, title[1]))
    return windows


def find_window():
    matches = steam_windows()
    active = window_ids("_NET_ACTIVE_WINDOW")
    match = [w for w in matches if active == [w.id]]
    if len(match) != 1:
        raise Uncertain("Steam Settings or Controller Layout must be the active window")
    return match[0]


def lines_from_tsv(data, scale=2):
    groups = {}
    for item in csv.DictReader(io.StringIO(data.decode()), delimiter="\t"):
        if item.get("level") != "5" or not (item.get("text") or "").strip():
            continue
        key = tuple(item[name] for name in ("page_num","block_num","par_num","line_num"))
        groups.setdefault(key, []).append(item)
    lines = []
    for words in groups.values():
        boxes = []
        for word in words:
            x,y,w,h = [int(word[name]) for name in ("left","top","width","height")]
            boxes.append((word["text"], Rect(x//scale, y//scale, w//scale, h//scale)))
        lines.append(boxes)
    return lines


def exact_label(lines, phrase):
    target = phrase.split()
    hits = []
    for line in lines:
        for start in range(len(line)-len(target)+1):
            subset = line[start:start+len(target)]
            if [word for word,_ in subset] != target:
                continue
            boxes = [box for _,box in subset]
            x, y = min(b.x for b in boxes), min(b.y for b in boxes)
            hits.append(Rect(x,y,max(b.x+b.w for b in boxes)-x,max(b.y+b.h for b in boxes)-y))
    if len(hits) != 1:
        raise Uncertain(f"exact OCR label {phrase!r} was missing or ambiguous")
    return hits[0]


def identity_box(lines, spellings):
    for spelling in spellings:
        try:
            return exact_label(lines, spelling)
        except Uncertain:
            continue
    raise Uncertain("expected Steam identity was not found by exact OCR")


class Desktop:
    def __init__(self, helper, gate, scratch, evidence=None):
        self.gate = gate
        self.scratch = scratch
        self.evidence = evidence
        self.session = os.environ.get("XDG_SESSION_TYPE", "unknown")
        self.compositor = next((name for name in ("kwin_wayland","kwin_x11","gnome-shell")
                                if name in run(["ps","-eo","comm"]).decode().splitlines()), "unknown")
        self.capture_method = "ImageMagick X11 window"
        self.burst_method = "persistent X11 capture"
        self.helper = subprocess.Popen([str(helper),str(gate.stop)], stdin=subprocess.PIPE,
                                       stdout=subprocess.PIPE, text=True)
        self.capture_helper = subprocess.Popen([str(helper), "--capture"], stdin=subprocess.PIPE,
                                               stdout=subprocess.PIPE)
        self.window = None

    def close(self):
        for helper in (self.helper, self.capture_helper):
            helper.stdin.close()
            try:
                helper.wait(timeout=5)
            except subprocess.TimeoutExpired:
                helper.kill()
                helper.wait()
            helper.stdout.close()

    def select(self, allow_activation=False):
        try:
            self.window = find_window()
        except Uncertain:
            if not allow_activation:
                raise
            windows = [window for window in steam_windows() if window.title == "Steam Settings"]
            if len(windows) != 1:
                raise Uncertain("expected a single Steam Settings window for activation") from None
            self.window = windows[0]
            if not self.gate.send("activate", lambda action: self._send(action, (0, 0))):
                raise Uncertain("desktop control paused or stopped") from None
            deadline = time.monotonic() + 2
            while not self.focused() and time.monotonic() < deadline:
                time.sleep(.05)
            if not self.focused():
                raise Uncertain("compositor refused Steam Settings activation") from None
        return self.window

    def focused(self):
        return self.window is not None and window_ids("_NET_ACTIVE_WINDOW") == [self.window.id]

    def await_settings_foreground(self, probe_alive, timeout=15):
        def check():
            if not self.window or self.window.title != "Steam Settings":
                settings = [window for window in steam_windows() if window.title == "Steam Settings"]
                if len(settings) != 1:
                    return False
                self.window = settings[0]
            try:
                return self.gate.send("foreground", lambda action: self._send(action, (0, 0)))
            except Uncertain:
                return False
        return stable_foreground(check, lambda: self.gate.ready() and probe_alive(), timeout)

    def capture(self):
        if not self.gate.ready():
            raise Uncertain("desktop control paused or stopped")
        if not self.focused():
            raise Uncertain("Steam window lost focus")
        try:
            return Frame.ppm(run(["import","-window",self.window.id,"-depth","8","ppm:-"]))
        except Uncertain:
            if self.session != "wayland" or self.compositor != "kwin_wayland" or not self.focused():
                raise
            self.capture_method = "KDE active-window screenshot"
            return self.kde_capture()

    def burst_capture(self):
        if not self.gate.ready():
            raise Uncertain("desktop control paused or stopped")
        pipe = self.capture_helper
        try:
            pipe.stdin.write(f"{self.window.id}\n".encode())
            pipe.stdin.flush()
            if not select.select([pipe.stdout], [], [], 1)[0]:
                raise Uncertain("X11 frame capture timed out")
            header = pipe.stdout.readline().split()
            if len(header) != 2:
                self.burst_method = "persistent X11 capture with screenshot fallback"
                return self.capture()
            width, height = map(int, header)
            pixels = pipe.stdout.read(width * height * 3)
        except (BrokenPipeError, ValueError) as error:
            raise Uncertain("X11 frame capture failed") from error
        if len(pixels) != width * height * 3:
            raise Uncertain("incomplete X11 burst frame")
        return Frame(width, height, pixels)

    def kde_capture(self):
        # Spectacle is the KDE-authorized screenshot client for native Wayland windows.
        with tempfile.TemporaryDirectory(dir=self.scratch) as directory:
            output = Path(directory) / "window.png"
            run(["spectacle","--background","--activewindow","--nonotify","--output",str(output)])
            return Frame.ppm(run(["magick",str(output),"-depth","8","ppm:-"]))

    def ocr(self, frame):
        scaled = run(["magick","ppm:-","-resize","200%","ppm:-"],frame.ppm_bytes())
        return lines_from_tsv(run(["tesseract","stdin","stdout","-l","eng","--psm","11","tsv"],
                                  scaled,{**os.environ,"OMP_THREAD_LIMIT":"1"}))

    def read_number(self, frame, region):
        cropped = frame.crop(region).ppm_bytes()
        scaled = run(["magick","ppm:-","-colorspace","gray","-auto-level","-resize","300%",
                      "-bordercolor","black","-border","8","ppm:-"],cropped)
        text = run(["tesseract","stdin","stdout","-l","eng","--psm","7","-c",
                    "tessedit_char_whitelist=0123456789"],scaled,
                   {**os.environ,"OMP_THREAD_LIMIT":"1"})
        return numeric_value(text.decode())

    def _send(self, action, point):
        x, y = point
        self.helper.stdin.write(f"{action} {self.window.id} {x} {y}\n")
        self.helper.stdin.flush()
        if not select.select([self.helper.stdout], [], [], 2)[0]:
            raise Uncertain("XTest helper did not acknowledge input")
        result = self.helper.stdout.readline().strip()
        if result != "sent":
            raise Uncertain(f"XTest action refused: {result or 'helper exited'}")

    def dispatch(self, operation, point=(0, 0)):
        def send(action):
            if not self.focused():
                raise Uncertain("Steam window lost focus before input")
            self._send(action, point)
        if not self.gate.send(operation, send):
            raise Uncertain("desktop control paused or stopped")

    def screen(self, role, label=None):
        try:
            candidate = find_window()
        except Uncertain:
            return None
        if not candidate.title.startswith(role):
            return None
        previous = self.window
        self.window = candidate
        try:
            frame = self.capture()
            if label:
                exact_label(self.ocr(frame), label)
        except Uncertain:
            self.window = previous
            return None
        return frame

    def await_screen(self, role, label=None, timeout=4):
        deadline = time.monotonic() + timeout
        while self.gate.ready() and time.monotonic() < deadline:
            frame = self.screen(role, label)
            if frame is not None:
                return frame
            time.sleep(.05)
        raise Uncertain("expected Steam screen did not appear after input")

    def act(self, operation, point=(0, 0), next_role=None):
        self.dispatch(operation, point)
        return self.await_screen(next_role) if next_role else None

    def log_receipt(self, entry):
        if self.evidence:
            with (self.evidence / "navigation.jsonl").open("a") as stream:
                print(json.dumps({"utc": datetime.now(timezone.utc).isoformat(), **entry}), file=stream)

    def click_label(self, phrase, next_role=None):
        frame = self.capture()
        point = exact_label(self.ocr(frame), phrase).center
        return self.act("click", point, next_role)

    def restore_settings_focus(self):
        deadline = time.monotonic() + 1
        while self.gate.ready() and time.monotonic() < deadline:
            if self.focused():
                return
            active = window_ids("_NET_ACTIVE_WINDOW")
            if len(active) == 1 and int(active[0], 16):
                owner = run(["xprop", "-id", active[0], "WM_CLASS"]).decode()
                if re.search(r'WM_CLASS.*"(?:steam|steamwebhelper)"', owner, re.IGNORECASE):
                    self.select(allow_activation=True)
                    return
                raise Uncertain("a different app took focus before the retry")
            time.sleep(.05)
        raise Uncertain("Steam focus did not settle before the retry")

    def navigate(self, phrase, next_role, label=None, identity=None, probe_alive=lambda: True):
        for attempt in (1, 2):
            if not self.gate.ready():
                raise Uncertain("desktop control paused or stopped")
            receipt = dict(step=phrase, attempt=attempt, expected_window=next_role, expected_text=label)
            try:
                # A late receipt may arrive after the first transition deadline.
                after = self.screen(next_role, label) if attempt == 2 else None
                if after is None:
                    if attempt == 2 and not self.focused():
                        try:
                            self.restore_settings_focus()
                        except Uncertain:
                            # Wait for the operator to return to Settings instead of activating another app.
                            pass
                    receipt["foreground_ms"] = self.await_settings_foreground(probe_alive)
                    frame = self.capture()
                    text = self.ocr(frame)
                    target = exact_label(text, phrase)
                    if identity and abs(target.center[1] - identity_box(text, identity).center[1]) > 35:
                        raise Uncertain("Details does not belong to the identified controller row")
                    receipt["target"] = target.center
                    # OCR takes time, so require a fresh settled interval before moving.
                    receipt["foreground_ms"] = self.await_settings_foreground(probe_alive)
                    self.dispatch("click", target.center)
                    receipt["pointer"] = "settled on expected window"
                    after = self.await_screen(next_role, label)
                self.log_receipt({**receipt, "outcome": "transition"})
                self.save_transition(phrase, after)
                return after
            except Uncertain as error:
                self.log_receipt({**receipt, "outcome": str(error)})

        print(f"Manual step needed in Steam: {phrase}. The pointer is idle.", flush=True)
        self.log_receipt(dict(step=phrase, outcome="manual hand-back"))
        while self.gate.ready() and probe_alive():
            after = self.screen(next_role, label)
            if after is not None:
                self.log_receipt(dict(step=phrase, outcome="manual transition"))
                self.save_transition(phrase, after)
                return after
            time.sleep(.2)
        raise Uncertain("manual navigation interrupted")

    def save_transition(self, phrase, frame):
        if self.evidence:
            (self.evidence / f"transition-{phrase.lower().replace(' ', '-')}.ppm").write_bytes(frame.ppm_bytes())
