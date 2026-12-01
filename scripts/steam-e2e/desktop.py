"""Steam window discovery, guarded XTest input and exact English OCR."""
from collections import deque
from dataclasses import dataclass
import csv
import io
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


class Desktop:
    def __init__(self, helper, gate, scratch, evidence=None):
        self.gate = gate
        self.scratch = scratch
        self.evidence = evidence
        self.session = os.environ.get("XDG_SESSION_TYPE", "unknown")
        self.compositor = next((name for name in ("kwin_wayland","kwin_x11","gnome-shell")
                                if name in run(["ps","-eo","comm"]).decode().splitlines()), "unknown")
        self.capture_method = "ImageMagick X11 window"
        self.helper = subprocess.Popen([str(helper),str(gate.stop)], stdin=subprocess.PIPE,
                                       stdout=subprocess.PIPE, text=True)
        self.window = None

    def close(self):
        self.helper.stdin.close()
        self.helper.wait(timeout=5)
        self.helper.stdout.close()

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
        if not select.select([self.helper.stdout], [], [], 1)[0]:
            raise Uncertain("XTest helper did not acknowledge input")
        result = self.helper.stdout.readline().strip()
        if result != "sent":
            raise Uncertain(f"XTest action refused: {result or 'helper exited'}")

    def act(self, operation, point=(0,0), next_role=None, before=None, after_label=None):
        before = before or self.capture()
        def dispatch(action):
            if not self.focused():
                raise Uncertain("Steam window lost focus before input")
            self._send(action, point)
        if not self.gate.send(operation, dispatch):
            raise Uncertain("desktop control paused or stopped")
        deadline = time.monotonic() + 4
        while time.monotonic() < deadline:
            if next_role:
                next_window = None
                try:
                    next_window = find_window()
                except Uncertain:
                    pass
                if next_window and next_window.title.startswith(next_role):
                    self.window = next_window
                    after = self.capture()
                    if self.evidence:
                        (self.evidence/"last-transition.ppm").write_bytes(after.ppm_bytes())
                    if after_label:
                        try:
                            exact_label(self.ocr(after),after_label)
                        except Uncertain:
                            time.sleep(.05)
                            continue
                    return after
                if next_window and self.window != next_window:
                    raise Uncertain("unexpected Steam window after input")
            else:
                after = self.capture()
                if (before.w,before.h,before.rgb) != (after.w,after.h,after.rgb):
                    return after
            time.sleep(0.05)
        raise Uncertain("expected Steam screen did not appear after input")

    def click_label(self, phrase, next_role=None):
        frame = self.capture()
        point = exact_label(self.ocr(frame),phrase).center
        return self.act("click",point,next_role=next_role,before=frame)
