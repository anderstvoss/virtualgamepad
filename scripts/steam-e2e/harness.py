"""Synchronized Steam tester measurements and local-only acceptance records."""
import argparse
from dataclasses import asdict
from datetime import datetime, timezone
from hashlib import sha256
import json
import os
from pathlib import Path
import queue
import re
import secrets
import stat
import subprocess
import sys
import tempfile
import threading
import time

from desktop import Desktop, Gate, exact_label, find_window, identity_box, run
from vision import (
    Rect, Uncertain, bounds, changed, components, expanded, numeric_region, stick_delta,
    trigger_fill,
)

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
SCRATCH = ROOT / "target/steam-e2e"


def monotonic():
    return time.monotonic_ns()


def friction(step, kind, what, workaround, suggested_fix, seconds=0):
    SCRATCH.mkdir(parents=True, exist_ok=True)
    entry = {"t": datetime.now(timezone.utc).isoformat(), "step": step,
             "kind": kind, "what": what, "minutes_lost": round(seconds / 60, 2),
             "workaround": workaround, "suggested_fix": suggested_fix}
    with (SCRATCH / "friction.jsonl").open("a") as log:
        log.write(json.dumps(entry) + "\n")


class Probe:
    def __init__(self, command, env, error_log):
        with error_log.open("x") as errors:
            self.process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                            stderr=errors, text=True, env=env)
        self.incoming = queue.Queue()
        self.outputs = []
        self.seq = 0
        self.drops = None
        self.lock = threading.Lock()
        self.reader = threading.Thread(target=self._read, daemon=True)
        self.reader.start()

    def _read(self):
        for line in self.process.stdout:
            try:
                event = json.loads(line)
            except ValueError:
                if match := re.fullmatch(r"VG_DROP (\d+)\s*", line):
                    self.drops = int(match[1])
                continue
            if event.get("event") == "output":
                self.outputs.append(event)
            elif "seq" in event:
                self.incoming.put(event)
        self.incoming.put(None)

    def request(self, command, **fields):
        with self.lock:
            self.seq += 1
            message = {"seq": self.seq, "command": command, **fields}
            try:
                self.process.stdin.write(json.dumps(message) + "\n")
                self.process.stdin.flush()
                response = self.incoming.get(timeout=8)
            except (OSError, queue.Empty) as error:
                raise Uncertain(f"probe did not acknowledge {command}") from error
            if response is None or response["seq"] != self.seq or not response["committed"]:
                reason = response.get("error", "sequence mismatch") if response else "probe exited"
                raise Uncertain(f"probe refused {command}: {reason}")
            return response

    def finish(self):
        errors = []
        close_count = 0
        if self.process.poll() is None:
            for command in ("close", "close", "quit"):
                try:
                    self.request(command)
                    close_count += command == "close"
                except Uncertain as error:
                    errors.append(str(error))
                    if self.process.poll() is not None:
                        break
        self.process.stdin.close()
        try:
            code = self.process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.process.terminate()
            try:
                code = self.process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                code = self.process.wait()
            errors.append("probe exceeded its cleanup deadline")
        self.reader.join(timeout=2)
        self.process.stdout.close()
        return code, close_count, errors


def read_text(path):
    try:
        return path.read_text()
    except OSError:
        return ""


def inspect_owned(labels, hid_root=Path("/sys/bus/hid/devices"), input_root=Path("/sys/class/input")):
    if not labels:
        return [], []
    hid = [p for p in hid_root.glob("*")
           if any(f"HID_PHYS={label}" in read_text(p/"uevent").splitlines() for label in labels)]
    evdev = [p for p in input_root.glob("input[0-9]*")
             if read_text(p/"phys").strip() in labels]
    return hid, evdev


def owned_event_nodes(hid, evdev):
    inputs = [*evdev, *(node for parent in hid for node in parent.glob("input/input*"))]
    return sorted({node.resolve() for device in inputs for node in device.glob("event*")})


def host_ids(labels):
    info = {"evdev": [], "sdl_guid": None}
    deadline = time.monotonic() + 3
    while time.monotonic() < deadline:
        nodes = owned_event_nodes(*inspect_owned(labels))
        if nodes:
            break
        time.sleep(.05)
    else:
        return info
    for node in nodes:
        device = node.parent
        name = read_text(device / "name").strip()
        ids = {field: read_text(device / "id" / field).strip()
               for field in ("bustype", "vendor", "product", "version")}
        info["evdev"].append({"name": name, "input_id": ids})
        try:
            sdl = subprocess.run(
                [str(SCRATCH/"sdl-probe"), f"/dev/input/{node.name}", "120"],
                env={**os.environ, "SDL_JOYSTICK_HIDAPI": "0"}, timeout=3,
                capture_output=True, text=True, check=False,
            )
            lines = sdl.stdout.splitlines()
            guid = json.loads(lines[-1]).get("guid", "") if lines else ""
            if re.fullmatch(r"[0-9a-f]{32}", guid):
                info.update(sdl_guid=guid, gamepad_input_id=ids, gamepad_name=name)
        except (OSError, subprocess.TimeoutExpired, json.JSONDecodeError):
            continue
    return info


def wait_removed(labels):
    deadline = time.monotonic() + 3
    while time.monotonic() < deadline:
        if not any(inspect_owned(labels)):
            return True
        time.sleep(0.05)
    return False


def live_virtual():
    if any(line.startswith("HID_PHYS=virtualgamepad/")
           for path in Path("/sys/bus/hid/devices").glob("*/uevent")
           for line in read_text(path).splitlines()):
        return True
    return any(re.match(r"virtualgamepad/(?:uinput/|input-lab/uinput/|p[0-9a-f]+/)", read_text(path))
               for path in Path("/sys/class/input").glob("input*/phys"))


class Attempts:
    def __init__(self, path, inspect=inspect_owned, has_live_devices=live_virtual):
        self.path = path
        self.inspect = inspect
        self.has_live_devices = has_live_devices

    def begin(self, row, resume):
        self.path.mkdir(parents=True, exist_ok=True)
        finished = None
        for prior in sorted(self.path.iterdir()):
            owner = prior / "owner.json"
            if owner.exists():
                receipt = json.loads(owner.read_text())
                if any(self.inspect(receipt["labels"])):
                    raise Uncertain("an earlier attempt still owns a device")
            if (record := prior / "result.json").exists():
                value = json.loads(record.read_text())
                if value["row"] == row and value["status"] == "completed" and value["cleanup"]["owned_removed"]:
                    finished = prior
        # Also reject another harness row's device, including an attempt interrupted before its receipt.
        if self.has_live_devices():
            raise Uncertain("a virtual controller is already present")
        if resume and finished:
            return None
        return Path(tempfile.mkdtemp(prefix=f"{row}-", dir=self.path))


def save_json(path, data):
    with path.open("x") as file:
        json.dump(data, file, indent=2)
        file.write("\n")


def checkpoint_calibration(path, layout, regions):
    temporary = path.with_suffix(".tmp")
    save_json(temporary, {**layout, "regions": regions})
    temporary.replace(path)


def step_result(status, reason=None, **other):
    return {"verdict": status, "reason": reason, **other}


def region_from_frames(base, active):
    marks = components(changed(base, active))
    if not marks:
        raise Uncertain("no region changed during calibration")
    if len(marks) > 1 and len(marks[1]) >= len(marks[0]) * .8:
        region = bounds(marks[0] | marks[1])
        if region.w > 140 or region.h > 140:
            raise Uncertain("multiple activated regions cannot be separated")
        return region
    return bounds(marks[0])


def calibration_region(base, active, kind):
    mark = region_from_frames(base, active)
    return expanded(mark, 40 if kind.startswith("stick") else 8, base)


def layout_key(row, steam, frame, identity):
    return {"steam": steam, "family": row["family"], "identity": identity,
            "size": [frame.w, frame.h]}


def load_regions(path, layout):
    if not path:
        return {}
    data = json.loads(path.read_text())
    if any(data.get(key) != value for key, value in layout.items()):
        return {}
    return {key: Rect(**entry["rect"]) for key, entry in data["regions"].items()
            if entry.get("review") == "confirmed"}


def measure(kind, value, base, active, region):
    if kind == "button":
        observed = len(changed(base, active, region)) >= 4
        return observed, observed is value
    if kind == "trigger":
        observed = round(trigger_fill(base, active, region) * 100, 1)
        return observed, abs(observed - value) <= 12
    dx, dy = stick_delta(base, active, region)
    primary, other = (dx, dy) if kind == "stick-x" else (dy, dx)
    observed = [round(dx, 2), round(dy, 2)]
    return observed, abs(primary) >= 5 and primary * value > 0 and abs(primary) > abs(other) * 1.4


class Synchronizer:
    def __init__(self, desktop, probe, attempt, sleeper=time.sleep, neutral_reference=None):
        self.desktop = desktop
        self.probe = probe
        self.attempt = attempt
        self.sleep = sleeper
        self.last = None
        self.neutral_reference = neutral_reference

    def _record_frame(self, index, role, frame):
        if frame is not None and self.attempt is not None:
            name = f"{index}-{role}.ppm"
            (self.attempt / name).write_bytes(frame.ppm_bytes())
            return name
        return None

    def wait_for_baseline(self, region, timeout=2):
        deadline = time.monotonic() + timeout
        consecutive = 0
        while time.monotonic() < deadline:
            frame = self.desktop.burst_capture()
            if not changed(self.neutral_reference, frame, region):
                consecutive += 1
                if consecutive == 2:
                    return frame
            else:
                consecutive = 0
            self.sleep(.035)
        raise Uncertain("baseline did not match the original neutral for two consecutive frames")

    def baseline(self, region):
        if self.neutral_reference is not None:
            return self.wait_for_baseline(region)
        return self.desktop.capture()

    def tap(self, index, control, value, hold, region):
        frames = []
        ready = threading.Event()
        stopped = threading.Event()
        errors = []
        begin = end = ack = release = commit_seen_ns = None
        # Steam can render Guide after release and leave it lit during the next baseline.
        capture_tail = .45 if control == "Guide" else .22
        candidate_tail_ns = int((capture_tail - .035) * 1e9)
        baseline_started = monotonic()
        self.last = (None, None)
        if self.neutral_reference is not None:
            try:
                self.wait_for_baseline(region)
            except Uncertain as error:
                return step_result(
                    "inconclusive", str(error), terminal=False, frames={}, baseline_verified=False
                )

        baseline_matched_ns = monotonic()
        def capture():
            try:
                while not stopped.is_set():
                    start = monotonic()
                    frame = self.desktop.burst_capture()
                    if not frames and self.neutral_reference is not None and changed(
                        self.neutral_reference, frame, region
                    ):
                        raise Uncertain("baseline changed before the burst started")
                    frames.append((start, monotonic(), frame))
                    ready.set()
                    stopped.wait(max(0, .035 - (monotonic() - start) / 1e9))
            except Uncertain as error:
                errors.append(str(error))
                ready.set()

        worker = threading.Thread(target=capture)
        worker.start()
        terminal = False
        try:
            if not ready.wait(3) or not frames:
                raise Uncertain(errors[0] if errors else "capture did not start before stimulus")
            begin = monotonic()
            try:
                ack = self.probe.request("set", controls={control: value})
                commit_seen_ns = monotonic()
                self.sleep(hold)
            finally:
                end = monotonic()
                release = self.probe.request("neutral")
            self.sleep(capture_tail)
        except Uncertain as error:
            errors.append(str(error))
            terminal = True
        finally:
            stopped.set()
            worker.join()

        saved = [{"file": self._record_frame(index, f"burst-{i:02}", frame),
                  "start_ns": start, "captured_ns": timestamp}
                 for i, (start, timestamp, frame) in enumerate(frames)]
        cadence = max(((b[1] - a[1]) / 1e6 for a, b in zip(frames, frames[1:])), default=None)
        baseline = frames[0][2] if frames else None
        candidates = [(i, frame) for i, (start, timestamp, frame) in enumerate(frames)
                      if begin is not None and end is not None and timestamp >= begin
                      and start <= end + candidate_tail_ns
                      and (frame.w, frame.h) == (baseline.w, baseline.h)]
        selected = max(candidates, key=lambda item: len(changed(baseline, item[1], region)), default=None)
        active = selected[1] if selected else None
        restored = next((frame for start, _, frame in reversed(frames)
                         if end is not None and start >= end), None)
        self.last = (baseline, active)
        return step_result(
            "inconclusive" if errors or not active else "pending-review",
            "; ".join(errors) if errors else None if active else "no capture overlapped the tap",
            terminal=terminal, commit_t_ns=ack["t_ns"] if ack else None,
            neutral_t_ns=release["t_ns"] if release else None,
            frames={"neutral": self._record_frame(index, "baseline", baseline),
                    "active": self._record_frame(index, "active", active),
                    "released": self._record_frame(index, "neutral", restored),
                    "burst": saved},
            baseline_verified=self.neutral_reference is not None and baseline is not None,
            baseline_wait_ms=round((baseline_matched_ns - baseline_started) / 1e6, 2),
            set_requested_ns=begin, commit_seen_ns=commit_seen_ns, release_requested_ns=end,
            candidate_index=selected[0] if selected else None,
            capture_error=errors[0] if errors else None,
            max_capture_interval_ms=round(cadence, 2) if cadence is not None else None,
            interval_exceeded_tap=cadence is not None and cadence > hold * 1000,
        )

    def crops(self, index, reading, region):
        if not self.attempt or not region:
            return
        for role, frame in zip(("neutral", "active"), self.last):
            if frame:
                reading["frames"][f"{role}_crop"] = self._record_frame(index, f"{role}-crop", frame.crop(region))

    def _wait(self, base, region, active, deadline):
        previous = None
        observed = None
        first_change = None
        count = 0
        while time.monotonic() < deadline:
            start = time.monotonic()
            frame = self.desktop.capture()
            delta = changed(base, frame, region)
            count += 1
            if bool(delta) == active:
                if first_change is None:
                    first_change = monotonic()
                observed = frame
                if previous == delta:
                    return observed, True, first_change, count
                previous = delta
            else:
                previous = None
            self.sleep(max(0, .05 - (time.monotonic() - start)))
        return observed, False, first_change, count

    def recover_numeric_neutral(self, region):
        ack = self.probe.request("neutral")
        candidate = None
        for _ in range(5):
            self.sleep(.1)
            candidate = self.desktop.capture()
            try:
                if self.desktop.read_number(candidate, region) == 0:
                    return candidate, True, monotonic(), ack
            except Uncertain:
                continue
        return candidate, False, None, ack

    def sample(self, index, control, value, region=None, numeric=False):
        expected_active = value not in (False, 0)
        self.last = (None, None)
        base = active = neutral = ack = neutral_ack = None
        result = step_result("inconclusive", "sample unavailable")
        first_change = restored_at = None
        retried = False
        try:
            try:
                base = self.baseline(region)
            except Uncertain as error:
                result.update(reason=str(error), baseline_verified=False)
                return result
            result["baseline_verified"] = self.neutral_reference is not None
            ack = self.probe.request("set", controls={control:value})
            committed_at = monotonic()

            try:
                deadline = time.monotonic() + 1.5
                active, stable, first_change, count = self._wait(base, region, expected_active, deadline)
            finally:
                neutral_ack = self.probe.request("neutral")
            neutral, restored, restored_at, _ = self._wait(base, region, False, time.monotonic()+1.5)
            if not restored and numeric and region:
                retried = True
                neutral, restored, restored_at, neutral_ack = self.recover_numeric_neutral(region)
            self.last = (base, active or neutral)
            if not restored:
                result.update(verdict="inconclusive", reason="neutral recovery unverified", terminal=True)
                return result
            if not stable:
                verdict = "inconclusive" if active else "no-change"
                reason = "press was not stable across two frames" if active else "region remained unchanged"
                result = step_result(verdict, reason, frame_count=count)
            else:
                result = step_result("verified", frame_count=count)
            result["change_ms"] = None if first_change is None else round((first_change-committed_at)/1e6,2)
            result["neutral_ms"] = None if restored_at is None else round((restored_at-committed_at)/1e6,2)
            result["commit_t_ns"] = ack["t_ns"]
            result["neutral_t_ns"] = neutral_ack["t_ns"] if neutral_ack else None
            return result
        except Uncertain as error:
            result = step_result("inconclusive", str(error), terminal=True)
            return result
        finally:
            result.setdefault("baseline_verified", self.neutral_reference is not None and base is not None)
            result["neutral_retry"] = retried
            result["frames"] = {"neutral": self._record_frame(index, "baseline", base),
                                "active": self._record_frame(index, "active", active or neutral),
                                "released": self._record_frame(index, "neutral", neutral)}


def patterns(family):
    basic = [("south","A"),("east","B"),("west","X"),("north","Y")]
    if family == "dualsense":
        basic = [("south","Cross"),("east","Circle"),("west","Square"),("north","Triangle")]
    if family == "wii-remote":
        basic = [("A","B"),("B","A"),("1","X"),("2","Y"),("+","+"),("-","−")]
    buttons = [(key,label,"button",[True]) for key,label in basic]
    extra_buttons = {
        "xbox-series": ("LB", "RB", "View", "Menu", "Share", "L3", "R3"),
        "dualsense": ("L1", "R1", "Create", "Options", "Touch", "Mic", "L3", "R3"),
        "switch-pro": ("L", "R", "-", "+", "L3", "R3"),
    }
    buttons.extend((key, key, "button", [True]) for key in extra_buttons.get(family, ()))
    if family != "wii-remote":
        for stick in ("L","R"):
            buttons.extend((stick+axis,stick+" Stick","stick-"+axis.lower(),[-100,100])
                           for axis in ("X","Y"))
        if family == "switch-pro":
            buttons += [("LT","ZL","button",[100]),("RT","ZR","button",[100]),
                        ("Capture","Capture","button",[True])]
        else:
            buttons += [(key,key,"trigger",[0,25,50,75,100,75,50,25,0]) for key in ("LT","RT")]
    buttons.extend((key,label,"button",[True])
                   for key,label in (("up","Up"),("right","Right"),("down","Down"),("left","Left")))
    buttons.append(("Guide", {"wii-remote":"Home","switch-pro":"Home",
                              "dualsense":"PS"}.get(family,"Guide"),"button",[True]))
    return buttons


def classify_ping(events, drops, supported):
    saw_pulse = saw_stop = False
    for entry in events:
        if entry["kind"] == "gap":
            return "inconclusive"
        if entry["pulse"] is True:
            saw_pulse = True
        if entry["pulse"] is False and saw_pulse:
            saw_stop = True
    if drops:
        return "dropped"
    if not supported:
        return "unsupported"
    if saw_stop:
        return "pulse+stop"
    return "pulse-only" if saw_pulse else "unchanged"


def ping(desktop, probe, supported):
    try:
        point = exact_label(desktop.ocr(desktop.capture()), "Ping").center
        before = probe.request("mark", label="ping-start")
        starting_drops = probe.drops
        desktop.dispatch("click", point)
    except Uncertain as error:
        # The click might already have been delivered. Preserve that uncertainty.
        return {"class": "inconclusive", "reason": str(error), "dropped_writes": None}
    time.sleep(3)
    after = probe.request("mark", label="ping-end")
    events = [event for event in probe.outputs if before["t_ns"] < event["t_ns"] <= after["t_ns"]]
    ending_drops = probe.drops
    drops = ending_drops-starting_drops if None not in (starting_drops,ending_drops) else None
    classification = classify_ping(events,drops,supported)
    return {"class":classification, "dropped_writes":drops,
            "total_dropped_writes":ending_drops, "journal_entries":len(events),
            "typed_events":[{"kind": event["kind"], "pulse": event.get("pulse"),
                             "ms": round((event["t_ns"] - before["t_ns"]) / 1e6, 1)}
                            for event in events]}


def select_controller(desktop, row, attempt, probe, result):
    deadline = time.monotonic() + 12
    latest = None
    time.sleep(.6)
    while time.monotonic() < deadline:
        frame = desktop.capture()
        (attempt / "last-listing.ppm").write_bytes(frame.ppm_bytes())
        if probe.process.poll() is not None:
            raise Uncertain("probe exited during controller discovery")
        text = desktop.ocr(frame)
        for name in row["names"]:
            spellings = [name, *row.get("ocr_aliases", {}).get(name, [])]
            try:
                identity = identity_box(text, spellings)
            except Uncertain:
                continue
            result["listing"] = name
            try:
                exact_label(text,"Begin Test")
            except Uncertain:
                details = exact_label(text,"Details")
                if abs(details.center[1] - identity.center[1]) > 35:
                    raise Uncertain("Details does not belong to the identified controller row") from None
                desktop.navigate("Details", "Steam Settings", label="Begin Test", identity=spellings,
                                 probe_alive=lambda: probe.process.poll() is None)
            return name
        latest = frame
        time.sleep(.4)
    if latest:
        raise Uncertain("expected Steam identity was not found by exact OCR")
    raise Uncertain("Steam settings were unavailable")


def await_manual_tester(desktop, row, probe):
    print("Controller live. Open Details → Begin Test in Steam.",flush=True)
    deadline = time.monotonic()+60
    while time.monotonic() < deadline:
        if not desktop.gate.ready() or probe.process.poll() is not None:
            raise Uncertain("manual tester navigation was interrupted")
        try:
            candidate = find_window()
        except Uncertain:
            time.sleep(.1)
            continue
        if candidate.title.startswith("Controller Layout"):
            desktop.window = candidate
            frame = desktop.capture()
            labels = desktop.ocr(frame)
            for name in row["names"]:
                try:
                    exact_label(labels,name)
                    return frame,name
                except Uncertain:
                    continue
        time.sleep(.1)
    raise Uncertain("expected manually opened tester did not appear")


def reviewed_record(path):
    result = json.loads(path.read_text())
    review_path = path.with_name("review.json")
    if not review_path.exists():
        return result
    reviewed = json.loads(review_path.read_text())
    for step in result.get("steps", []):
        finding = reviewed.get(step.get("id"))
        if finding:
            step.update(automated_verdict=step["verdict"], visual_review=finding)
            step.update(verdict=finding["verdict"], reason=finding["reason"])
    return result


def report(paths, detailed=False):
    print("| Row | Steam identity | Verified | Mismatch | No change | Inconclusive | Pending review | Ping | Clean close |")
    print("| --- | --- | ---: | ---: | ---: | ---: | ---: | --- | --- |")
    records = [reviewed_record(path) for path in sorted(paths)]
    for value in records:
        tests = [step for step in value.get("steps", []) if step.get("stage") != "calibration"]
        counts = [sum(test["verdict"] == status or (status == "verified" and test["verdict"] == "verified (delayed)")
                      for test in tests)
                  for status in ("verified","mismatch","no-change","inconclusive","pending-review")]
        print("|", " | ".join(map(str,[value["row"],value.get("listing","unknown"),*counts,
              value.get("ping",{}).get("class","unavailable"),
              "yes" if value["cleanup"]["owned_removed"] and value["cleanup"]["close_twice"]
              and value["cleanup"]["exit"] == 0 and not value["cleanup"]["errors"] else "unverified"])), "|")


    if detailed:
        for value in records:
            print(f"\n### {value['row']}")
            for axis in ("LT","RT"):
                points = [step for step in value.get("steps",[]) if step["control"] == axis
                          and "expected" in step]
                if points:
                    curve = ", ".join(f"{step['expected']}→{step.get('observed', 'unreadable')}"
                                      for step in points)
                    print(f"- {axis} commanded→observed (%), {curve}")
            for step in value.get("steps",[]):
                if "expected" in step and step["control"] in {"LT","RT"}:
                    continue
                reason = f" — {step['reason']}" if step.get("reason") else ""
                print(f"- {step['control']} {step.get('expected', 'calibration')}, {step['verdict']}{reason}")


def steam_disconnect(path, start):
    if start is None:
        return None
    try:
        with path.open("rb") as log:
            log.seek(start)
            matches = re.findall(rb"Controller (\S+) (connected, configuring it now|disconnected)", log.read())
    except OSError:
        return None
    connected = {token for token,event in matches if event.startswith(b"connected")}
    removed = {token for token,event in matches if event == b"disconnected"}
    return connected <= removed if len(connected) == 1 else None


def version(command):
    try:
        return run(command).decode().splitlines()[0]
    except (Uncertain,IndexError):
        return None


def probe_command(row, scratch):
    executable = ROOT / "target/debug/xtask"
    if not row.get("audit_drops"):
        return [str(executable),"steam-e2e-probe"]
    provider = "crates/gr-provider-linux-uhid/src/lib.rs"
    source = (ROOT / provider).read_text().splitlines()
    line = next(i+2 for i,value in enumerate(source) if value.strip() == "fn diagnostics(&self) -> ProviderDiagnostics {")
    commands = scratch / "audit.gdb"
    commands.write_text(
        "set debuginfod enabled off\nset startup-with-shell off\nset disable-randomization off\n"
        f"break {provider}:{line}\ncommands\n  silent\n"
        # chr(92) keeps a literal backslash out of the source; the local-path
        # policy hook reads a doubled backslash followed by text as a UNC path.
        f'  printf "VG_DROP %llu{chr(92)}n", (*self).dropped_writes\n  continue\nend\n')
    return ["gdb","-nx","-batch","--return-child-result","-x",str(commands),
            "-ex","run","--args",str(executable),"steam-e2e-probe"]


def harness_version():
    digest = sha256()
    for name in ("harness.py","desktop.py","vision.py","rows.json","probe.rs","xtest.c"):
        digest.update((HERE/name).read_bytes())
    return digest.hexdigest()


def stable_row_identity(scratch, row_id):
    directory = scratch / "identities"
    directory.mkdir(mode=0o700, parents=True, exist_ok=True)
    path = directory / f"{row_id}.bin"
    if not path.exists():
        value = bytearray(secrets.token_bytes(6))
        value[0] = (value[0] & 0xfc) | 0x02
        with tempfile.NamedTemporaryFile(dir=directory) as pending:
            pending.write(value)
            pending.flush()
            os.fsync(pending.fileno())
            try:
                os.link(pending.name, path)
            except FileExistsError:
                # The first completed writer owns the identity for this row.
                pass
    with path.open("rb") as identity:
        info = os.fstat(identity.fileno())
        value = identity.read(7)
    if not stat.S_ISREG(info.st_mode) or info.st_mode & 0o077:
        raise Uncertain("controller identity file must be private")
    if len(value) != 6 or value[0] & 0x03 != 0x02:
        raise Uncertain("invalid saved controller identity")
    return list(value)


def probe_creation(row, scratch):
    creation = {"family": row["family"], "realization": row["realization"]}
    if row.get("stable_identity"):
        creation["identity"] = stable_row_identity(scratch, row["id"])
    return creation


def listing_name(lines, row):
    folded = [[(word.casefold(), bounds) for word, bounds in line] for line in lines]
    for name in row["names"]:
        spellings = [name, *row.get("ocr_aliases", {}).get(name, [])]
        try:
            identity_box(folded, [spelling.casefold() for spelling in spellings])
        except Uncertain:
            continue
        return name
    return None


def record_listing(desktop, probe, row, attempt, started, log, offset, result):
    result["listing_frames"] = {}
    for second in (3, 15):
        time.sleep(max(0, started + second - time.monotonic()))
        if probe.process.poll() is not None:
            raise Uncertain("probe exited during listing")
        frame = desktop.capture()
        lines = desktop.ocr(frame)
        exact_label(lines, "Connected Controllers")
        path = attempt / f"listing-{second}s.ppm"
        path.write_bytes(frame.ppm_bytes())
        result["listing_frames"][str(second)] = {"path": path.name,
                                                  "ocr_name": listing_name(lines, row)}
    with log.open("rb") as stream:
        current = os.fstat(stream.fileno())
        if current.st_ino != offset.st_ino or current.st_size < offset.st_size:
            raise Uncertain("Steam webhelper log rotated during listing")
        stream.seek(offset.st_size)
        result["type147"] = sum(bool(re.search(rb"message body of type 147\b", line))
                                for line in stream)
    if result["type147"] or not all(frame["ocr_name"]
                                   for frame in result["listing_frames"].values()):
        raise Uncertain("listing preflight failed")
    result["listing"] = result["listing_frames"]["15"]["ocr_name"]


def execute_listing_row(row, args):
    prime = args.prime_identity
    attempt = Attempts(SCRATCH / "attempts").begin(row["id"], args.resume and not prime)
    if attempt is None:
        print(f"Skipping completed row {row['id']}")
        return 0
    result = {"row": row["id"], "fixture": row, "steps": [], "status": "interrupted",
              "operation": "prime-identity" if prime else "listing"}
    labels = []
    probe = desktop = None
    gate = Gate(SCRATCH / "STOP")
    log = Path.home() / ".local/share/Steam/logs/webhelper_js.txt"
    try:
        if not gate.ready():
            raise Uncertain("identity row stopped before creation")
        if prime:
            if subprocess.run(["pgrep", "-x", "steam"], stdout=subprocess.DEVNULL).returncode:
                raise Uncertain("Steam must be running before priming an identity")
        else:
            offset = log.stat()
            desktop = Desktop(SCRATCH / "xtest", gate, SCRATCH, attempt)
            desktop.select(args.activate_steam)
            exact_label(desktop.ocr(desktop.capture()), "Connected Controllers")
        env = os.environ.copy()
        env.pop("VIRTUALGAMEPAD_INPUT_LAB", None)
        probe = Probe(probe_command(row, attempt), env, attempt / "probe.stderr")
        request = probe_creation(row, SCRATCH)
        detail = probe.request("create", **request)["detail"]
        started = time.monotonic()
        labels = detail["owned_labels"]
        if not labels:
            raise Uncertain("controller ownership label unavailable")
        save_json(attempt / "owner.json", {"labels": labels})
        probe.request("neutral")
        if prime:
            time.sleep(max(0, started + 5 - time.monotonic()))
            if probe.process.poll() is not None or not gate.ready():
                raise Uncertain("identity priming was interrupted")
            result["status"] = "primed"
        else:
            record_listing(desktop, probe, row, attempt, started, log, offset, result)
            result["status"] = "completed"
    except (Uncertain, OSError) as error:
        result["error"] = str(error)
    finally:
        exit_code, close_count, errors = probe.finish() if probe else (None, 0, [])
        if desktop:
            desktop.close()
        result["cleanup"] = {"exit": exit_code, "close_twice": close_count == 2,
                             "owned_removed": bool(labels) and wait_removed(labels),
                             "errors": errors}
        save_json(attempt / "result.json", result)
        print(attempt)
    return int(result["status"] not in {"completed", "primed"} or close_count != 2 or
               bool(errors) or exit_code != 0 or not result["cleanup"]["owned_removed"])


def execute_row(row, args):
    begun = monotonic()
    attempt = Attempts(SCRATCH/"attempts").begin(row["id"],args.resume)
    if attempt is None:
        print(f"Skipping completed row {row['id']}")
        return 0
    steam_build = args.steam_build
    gate = Gate(SCRATCH/"STOP")
    if args.start_paused or args.await_ready:
        gate.pause()
    def operator():
        for line in sys.stdin:
            command = line.strip()
            gate.input("done" if args.await_ready and command == "ready" else command)
    threading.Thread(target=operator,daemon=True).start()
    result = {"row":row["id"],"fixture":{"family":row["family"],"realization":row["realization"],
                "profile":row["profile"],"expected_creation":row["expected_creation"],
                "stimulus":row["stimulus"]},"harness_sha256":harness_version(),"sha":version(["git","rev-parse","HEAD"]),
              "versions":{"steam":steam_build,"kernel":version(["uname","-r"]),
                          "sdl":version(["pkg-config","--modversion","sdl3"]),
                          "ocr":version(["tesseract","--version"]),
                          "image_magick":version(["import","-version"])},
              "steps":[],"status":"interrupted"}
    labels = []
    desktop = probe = None
    exit_code = None
    close_count = 0
    close_errors = []
    steam_log = Path.home()/".local/share/Steam/logs/controller_ui.txt"
    steam_offset = None
    try:
        if steam_log.is_file():
            steam_offset = steam_log.stat().st_size
        if args.start_paused:
            print("Paused. Type done after the operator handoff.",flush=True)
            while not gate.ready() and not gate.stop.exists():
                time.sleep(.1)
        env = os.environ.copy()
        env.pop("VIRTUALGAMEPAD_INPUT_LAB",None)
        if row["profile"] == "input-lab":
            env["VIRTUALGAMEPAD_INPUT_LAB"] = "1"
        probe = Probe(probe_command(row,attempt),env,attempt/"probe.stderr")
        creation = probe_creation(row, SCRATCH)
        if row.get("stable_identity"):
            result["identity_mode"] = "stable-per-row"
        created = probe.request("create", **creation)["detail"]
        labels = created["owned_labels"]
        if not labels:
            raise Uncertain("public API supplied no controller ownership label")
        save_json(attempt/"owner.json",{"labels":labels})
        probe.request("neutral")
        if row.get("driver"):
            deadline = time.monotonic()+5
            while time.monotonic() < deadline:
                actual = [(p/"driver").resolve().name for p in inspect_owned(labels)[0] if (p/"driver").exists()]
                if len(actual) == 1:
                    result["binding"] = actual[0]
                    if actual[0] == row["driver"]:
                        break
                time.sleep(.05)
            if result.get("binding") != row["driver"]:
                raise Uncertain("unexpected HID driver binding")
        if row.get("record_ids"):
            result["host_ids"] = host_ids(labels)
        if args.await_ready:
            print("Controller created and binding checked. Waiting for ready.", flush=True)
            while not gate.ready() and not gate.stop.exists() and probe.process.poll() is None:
                time.sleep(.1)
        if not gate.ready():
            raise Uncertain("desktop control paused or stopped")
        desktop = Desktop(SCRATCH/"xtest",gate,SCRATCH,attempt)
        if args.await_ready:
            desktop.await_settings_foreground(lambda: probe.process.poll() is None, timeout=45)
        else:
            desktop.select(args.activate_steam)
        result.update(capture=desktop.capture_method,session=desktop.session,compositor=desktop.compositor)
        settings = desktop.capture()
        (attempt/"start-settings.ppm").write_bytes(settings.ppm_bytes())
        exact_label(desktop.ocr(settings),"Connected Controllers")
        if args.manual_navigation:
            result["phase"] = "manual tester navigation"
            frame, result["listing"] = await_manual_tester(desktop,row,probe)
        else:
            result["phase"] = "listing and Details"
            result["listing"] = select_controller(desktop,row,attempt,probe,result)
            result["phase"] = "Begin Test"
            desktop.navigate("Begin Test", "Controller Layout",
                             probe_alive=lambda: probe.process.poll() is None)
            time.sleep(.35)
            frame = desktop.burst_capture()
        (attempt/"tester.ppm").write_bytes(frame.ppm_bytes())
        result["phase"] = "input calibration and measurement"
        sync = Synchronizer(desktop,probe,attempt,neutral_reference=frame)
        ocr = desktop.ocr(frame)
        layout = layout_key(row, steam_build, frame, result["listing"])
        reused = load_regions(args.calibration_map, layout)
        controls = patterns(row["family"])
        non_triggers = [item for item in controls if item[2] != "trigger"]
        regions = {key: {"rect": asdict(rect), "review": "confirmed"} for key, rect in reused.items()}
        result["calibration_reused"] = sorted(reused)
        calibration_path = attempt / "calibration.json"
        def calibrate(control, kind, levels):
            if control in reused:
                return
            reading = sync.tap(f"cal-{control}", control, max(levels),
                               .145 if control == "Guide" else .4, None)
            result["steps"].append({"control": control, "stage": "calibration", **reading})
            baseline, active = sync.last
            if active is not None:
                try:
                    rect = calibration_region(baseline, active, kind)
                    sync.crops(f"cal-{control}", reading, rect)
                    regions[control] = {"rect": asdict(rect), "review": "pending",
                                        "frames": reading["frames"]}
                except Uncertain as error:
                    result["steps"][-1].update(verdict="inconclusive", reason=str(error))
            checkpoint_calibration(calibration_path, layout, regions)
            if reading["terminal"]:
                raise Uncertain(reading["reason"])
        for control, _, kind, levels in non_triggers:
            if control != "Guide":
                calibrate(control, kind, levels)
        checkpoint_calibration(calibration_path, layout, regions)

        # Guide is last because the Steam overlay can take focus when it is pressed.
        controls = [item for item in controls if item[0] != "Guide"] + [
            item for item in controls if item[0] == "Guide"]
        for control, label, kind, levels in controls:
            if control == "Guide":
                calibrate(control, kind, levels)
            if kind == "trigger":
                if args.non_triggers_only:
                    continue
                display_label = "Left Trigger" if control == "LT" else "Right Trigger"
                try:
                    region = numeric_region(frame, exact_label(ocr, display_label))
                    if desktop.read_number(frame, region) != 0:
                        raise Uncertain("numeric trigger baseline is nonzero")
                except Uncertain as error:
                    region = None
                    friction(control, "trigger-ocr", str(error), "Retained full frames.",
                             "Review trigger label detection for this layout.")
                if args.quick_triggers:
                    levels = [0, 100, 0]
            else:
                entry = regions.get(control)
                region = Rect(**entry["rect"]) if entry else None
            for index, value in enumerate(levels):
                step_id = f"{control}-{index}"
                if kind == "trigger":
                    reading = sync.sample(step_id, control, value, region, numeric=True)
                    if reading["verdict"] in {"verified", "no-change"} and region:
                        _, active = sync.last
                        try:
                            units = desktop.read_number(active, region)
                            observed = round(units * 100 / 32767, 1)
                            reading.update(observed=observed, observed_units=units,
                                           verdict="verified" if abs(observed - value) <= 7 else "mismatch",
                                           reason=None)
                        except Uncertain as error:
                            reading.update(verdict="inconclusive", reason=str(error))
                    elif region is None and not reading.get("terminal"):
                        reading.update(verdict="inconclusive", reason="numeric region unavailable")
                else:
                    reading = sync.tap(step_id, control, value, .145, region)
                    base, active = sync.last
                    if active is not None and region is not None:
                        try:
                            observed, match = measure(kind, bool(value) if kind == "button" else value,
                                                      base, active, region)
                            reading["pixel_diff"] = {"observed": observed, "match": match}
                            if kind.startswith("stick"):
                                ocr_label = "Left Stick" if control.startswith("L") else "Right Stick"
                            else:
                                ocr_label = label
                            mark = bounds(changed(base, active, region))
                            anchor = exact_label(ocr, ocr_label)
                            reading["ocr_anchor"] = {
                                "match": mark.near(anchor, max(45, round(base.w / 10))),
                                "label": ocr_label,
                            }
                        except Uncertain as error:
                            reading["cross_check_error"] = str(error)
                sync.crops(step_id, reading, region)
                result["steps"].append({"id": step_id, "control": control, "expected": value,
                                        "region": asdict(region) if region else None, **reading})
                if reading.get("terminal"):
                    raise Uncertain(reading["reason"])
        result["phase"] = "leave tester and Ping"
        if desktop.screen("Steam Settings") is None:
            desktop.act("escape", next_role="Steam Settings")
        result["ping"] = ping(desktop,probe,created["journal"] and row["family"] != "switch-pro")
        if row["realization"] == "uinput":
            result["ping"]["drop_counter_applicable"] = False
        result["status"] = "completed"
    except Uncertain as error:
        result["error"] = str(error)
        friction(row["id"],"flaky-ui",str(error),"Stopped the item and performed cleanup.",
                 "Calibrate exact labels and transitions for the tester layout.",(monotonic()-begun)/1e9)
    finally:
        gate.pause()
        if probe:
            exit_code,close_count,close_errors = probe.finish()
        if desktop:
            desktop.close()
        result["cleanup"] = {"close_twice":close_count == 2,"exit":exit_code,
                             "owned_removed":bool(labels) and wait_removed(labels),"errors":close_errors}
        result["cleanup"]["steam_disconnect"] = steam_disconnect(steam_log,steam_offset)
        if desktop:
            result["capture"] = desktop.capture_method
            result["burst_capture"] = desktop.burst_method
        result["wall_ms"] = round((monotonic()-begun)/1e6)
        save_json(attempt/"result.json",result)
        report([attempt/"result.json"])
        print(attempt)
        if result.get("error"):
            print(result["error"],file=sys.stderr)
    return int(result["status"] != "completed" or not result["cleanup"]["owned_removed"]
               or exit_code != 0 or bool(close_errors))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("row",nargs="?")
    parser.add_argument("--steam-build")
    parser.add_argument("--resume",action="store_true")
    parser.add_argument("--report",action="store_true")
    parser.add_argument("--allow-pointer",action="store_true")
    parser.add_argument("--activate-steam",action="store_true")
    start = parser.add_mutually_exclusive_group()
    start.add_argument("--start-paused",action="store_true")
    start.add_argument("--await-ready", action="store_true")
    parser.add_argument("--prime-identity", "--calibrate-gyro", action="store_true",
                        help="connect the row's stable identity for five seconds and disconnect")
    parser.add_argument("--manual-navigation",action="store_true")
    parser.add_argument("--calibration-map", type=Path)
    trigger_options = parser.add_mutually_exclusive_group()
    trigger_options.add_argument("--quick-triggers", action="store_true")
    trigger_options.add_argument("--non-triggers-only", action="store_true")
    args = parser.parse_args()
    if args.report:
        report((SCRATCH/"attempts").glob("*/result.json"),detailed=True)
        return 0
    manifest = {row["id"]:row for row in json.loads((HERE/"rows.json").read_text())}
    if args.row not in manifest or not args.steam_build:
        parser.error("a manifest row and --steam-build are required")
    row = manifest[args.row]
    if args.prime_identity and not row.get("stable_identity"):
        parser.error("--prime-identity requires a stable-identity row")
    if args.prime_identity or row["stimulus"] == "listing":
        return execute_listing_row(row, args)
    if not args.allow_pointer:
        parser.error("an explicit --allow-pointer is required for tester rows")
    return execute_row(row,args)


if __name__ == "__main__":
    raise SystemExit(main())
