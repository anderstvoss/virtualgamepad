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
import subprocess
import sys
import tempfile
import threading
import time

from desktop import Desktop, Gate, exact_label, find_window, run
from vision import (
    Uncertain, bounds, changed, components, expanded, numeric_region, stick_delta,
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


def button_region(labels, expected, mark, frame):
    anchor = exact_label(labels, expected)
    if not mark.near(anchor, max(45, round(frame.w / 10))):
        raise Uncertain(f"highlight could not be associated with {expected}")
    return expanded(mark, 4, frame)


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
    def __init__(self, desktop, probe, attempt, sleeper=time.sleep):
        self.desktop = desktop
        self.probe = probe
        self.attempt = attempt
        self.sleep = sleeper
        self.last = None

    def _record_frame(self, index, role, frame):
        if frame is not None and self.attempt is not None:
            (self.attempt / f"{index}-{role}.ppm").write_bytes(frame.ppm_bytes())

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

    def sample(self, index, control, value, region=None, calibration=False, hold=None):
        expected_active = calibration or value not in (False, 0)
        base = active = neutral = ack = neutral_ack = None
        neutral_sent = threading.Event()
        release_errors = []
        release_responses = []
        result = step_result("inconclusive", "sample unavailable")
        first_change = restored_at = None
        try:
            base = self.desktop.capture()
            ack = self.probe.request("set", controls={control:value})
            committed_at = monotonic()

            def release():
                try:
                    neutral_sent.set()
                    response = self.probe.request("neutral")
                    release_responses.append(response)
                    return response
                except Uncertain as error:
                    release_errors.append(str(error))
                    return None

            timer = threading.Timer(hold, release) if hold else None
            if timer:
                timer.start()
            try:
                deadline = time.monotonic() + (hold or 1.5)
                active, stable, first_change, count = self._wait(base, region, expected_active, deadline)
            finally:
                if timer:
                    timer.join()
                if not neutral_sent.is_set():
                    release()
                if release_responses:
                    neutral_ack = release_responses[0]
            neutral, restored, restored_at, _ = self._wait(base, region, False, time.monotonic()+1.5)
            if release_errors or not restored:
                return step_result("inconclusive", "neutral recovery unverified", terminal=True)
            self.last = (base, active or neutral)
            if not stable:
                verdict = "inconclusive" if hold or active else "no-change"
                reason = "press was not stable across two frames" if active or hold else "region remained unchanged"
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
            self._record_frame(index, "baseline", base)
            self._record_frame(index, "active", active)
            self._record_frame(index, "neutral", neutral)


def patterns(family):
    basic = [("south","A"),("east","B"),("west","X"),("north","Y")]
    if family == "dualsense":
        basic = [("south","Cross"),("east","Circle"),("west","Square"),("north","Triangle")]
    if family == "wii-remote":
        basic = [("A","B"),("B","A"),("1","X"),("2","Y"),("+","+"),("-","−")]
    buttons = [(key,label,"button",[True]) for key,label in basic]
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
    before = probe.request("mark", label="ping-start")
    starting_drops = probe.drops
    try:
        desktop.click_label("Ping")
    except Uncertain as error:
        # The click might already have been delivered. Preserve that uncertainty.
        return {"class":"inconclusive", "reason":str(error), "dropped_writes":None}
    time.sleep(3)
    after = probe.request("mark", label="ping-end")
    events = [event for event in probe.outputs if before["t_ns"] < event["t_ns"] <= after["t_ns"]]
    ending_drops = probe.drops
    drops = ending_drops-starting_drops if None not in (starting_drops,ending_drops) else None
    classification = classify_ping(events,drops,supported)
    return {"class":classification, "dropped_writes":drops,
            "total_dropped_writes":ending_drops, "journal_entries":len(events)}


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
            try:
                identity = exact_label(text,name)
            except Uncertain:
                continue
            result["listing"] = name
            try:
                exact_label(text,"Begin Test")
            except Uncertain:
                details = exact_label(text,"Details")
                if abs(details.center[1] - identity.center[1]) > 35:
                    raise Uncertain("Details does not belong to the identified controller row") from None
                desktop.act("click",details.center,before=frame,next_role="Steam Settings",
                            after_label="Begin Test")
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


def report(paths, detailed=False):
    print("| Row | Steam identity | Verified | Mismatch | No change | Inconclusive | Ping | Clean close |")
    print("| --- | --- | ---: | ---: | ---: | ---: | --- | --- |")
    records = [json.loads(path.read_text()) for path in sorted(paths)]
    for value in records:
        tests = value.get("steps",[])
        counts = [sum(test["verdict"] == status for test in tests)
                  for status in ("verified","mismatch","no-change","inconclusive")]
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
                print(f"- {step['control']} {step.get('expected','calibration')}, {step['verdict']}")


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
        '  printf "VG_DROP %llu\\n", (*self).dropped_writes\n  continue\nend\n')
    return ["gdb","-nx","-batch","--return-child-result","-x",str(commands),
            "-ex","run","--args",str(executable),"steam-e2e-probe"]


def harness_version():
    digest = sha256()
    for name in ("harness.py","desktop.py","vision.py","rows.json","probe.rs","xtest.c"):
        digest.update((HERE/name).read_bytes())
    return digest.hexdigest()


def execute_row(row, args):
    begun = monotonic()
    attempt = Attempts(SCRATCH/"attempts").begin(row["id"],args.resume)
    if attempt is None:
        print(f"Skipping completed row {row['id']}")
        return 0
    steam_build = args.steam_build
    gate = Gate(SCRATCH/"STOP")
    if args.start_paused:
        gate.pause()
    def operator():
        for line in sys.stdin:
            gate.input(line.strip())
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
            deadline = time.monotonic()+300
            while not gate.ready() and not gate.stop.exists() and time.monotonic() < deadline:
                time.sleep(.1)
        if not gate.ready():
            raise Uncertain("desktop control paused or stopped")
        desktop = Desktop(SCRATCH/"xtest",gate,SCRATCH,attempt)
        desktop.select(args.activate_steam)
        result.update(capture=desktop.capture_method,session=desktop.session,compositor=desktop.compositor)
        settings = desktop.capture()
        (attempt/"start-settings.ppm").write_bytes(settings.ppm_bytes())
        exact_label(desktop.ocr(settings),"Connected Controllers")
        env = os.environ.copy()
        env.pop("VIRTUALGAMEPAD_INPUT_LAB",None)
        if row["profile"] == "input-lab":
            env["VIRTUALGAMEPAD_INPUT_LAB"] = "1"
        probe = Probe(probe_command(row,attempt),env,attempt/"probe.stderr")
        created = probe.request("create",family=row["family"],realization=row["realization"])["detail"]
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
        if args.manual_navigation:
            result["phase"] = "manual tester navigation"
            frame, result["listing"] = await_manual_tester(desktop,row,probe)
        else:
            result["phase"] = "listing and Details"
            result["listing"] = select_controller(desktop,row,attempt,probe,result)
            result["phase"] = "Begin Test"
            desktop.click_label("Begin Test", next_role="Controller Layout")
            time.sleep(.35)
            frame = desktop.capture()
        (attempt/"tester.ppm").write_bytes(frame.ppm_bytes())
        result["phase"] = "input calibration and measurement"
        sync = Synchronizer(desktop,probe,attempt)
        ocr = desktop.ocr(frame)
        regions = {}
        step_number = 0
        for control,label,kind,levels in patterns(row["family"]):
            button = kind == "button"
            hold = None
            if button:
                hold = .145 if control in {"south","east","west","north","Guide","A","B","1","2"} else .28
            if kind == "trigger":
                try:
                    display_label = "Left Trigger" if control == "LT" else "Right Trigger"
                    region = numeric_region(frame, exact_label(ocr,display_label))
                    if desktop.read_number(frame,region) != 0:
                        raise Uncertain("numeric trigger baseline is nonzero")
                except Uncertain as error:
                    result["steps"].append({"control":control,"stage":"calibration",
                                            **step_result("inconclusive",str(error))})
                    continue
                regions[control] = {"rect":region,"kind":"numeric-trigger"}
                for value in levels:
                    reading = sync.sample(step_number,control,value,region)
                    step_number += 1
                    if reading["verdict"] in {"verified","no-change"}:
                        _, active = sync.last
                        try:
                            units = desktop.read_number(active,region)
                            observed = round(units * 100 / 32767,1)
                            reading.update(observed=observed,observed_units=units,
                                           verdict="verified" if abs(observed-value)<=7 else "mismatch",
                                           reason=None)
                        except Uncertain as error:
                            reading.update(verdict="inconclusive",reason=str(error))
                    result["steps"].append({"control":control,"expected":value,**reading})
                    if reading.get("terminal"):
                        raise Uncertain(reading["reason"])
                continue
            initial = max(levels)
            calibration = sync.sample(f"{step_number}-cal",control,initial,calibration=True,hold=hold)
            step_number += 1
            if calibration["verdict"] != "verified":
                result["steps"].append({"control":control,"stage":"calibration",**calibration})
                if calibration.get("terminal"):
                    raise Uncertain(calibration["reason"])
                continue
            base,active = sync.last
            try:
                mark = region_from_frames(base,active)
                if kind == "button":
                    region = button_region(ocr,label,mark,base)
                else:
                    region = expanded(mark,40,base)
                for other,details in regions.items():
                    if other[:1] == control[:1] and kind.startswith("stick") and details["kind"].startswith("stick"):
                        continue
                    if region.near(details["rect"], min(region.w,region.h,details["rect"].w,details["rect"].h)//2):
                        raise Uncertain(f"calibration overlaps {other}")
                regions[control] = {"rect":region,"kind":kind}
            except Uncertain as error:
                result["steps"].append({"control":control,"stage":"calibration",
                                        **step_result("inconclusive",str(error))})
                continue
            for value in levels:
                reading = sync.sample(step_number,control,value,region,hold=hold)
                step_number += 1
                if reading["verdict"] == "verified":
                    base,active = sync.last
                    try:
                        observed,verified = measure(kind, bool(value) if button else value, base,active,region)
                        reading.update(observed=observed,verdict="verified" if verified else "mismatch")
                    except Uncertain as error:
                        reading.update(verdict="inconclusive",reason=str(error))
                result["steps"].append({"control":control,"expected":value,**reading})
                if reading.get("terminal"):
                    raise Uncertain(reading["reason"])
        save_json(attempt/"calibration.json",{"steam":steam_build,"size":[frame.w,frame.h],
            "regions":{key:asdict(value["rect"]) for key,value in regions.items()}})
        result["phase"] = "leave tester and Ping"
        desktop.act("escape", next_role="Steam Settings")
        result["ping"] = ping(desktop,probe,created["journal"] and row["family"] != "switch-pro")
        if row["realization"] == "uinput":
            result["ping"]["total_dropped_writes"] = 0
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
    parser.add_argument("--start-paused",action="store_true")
    parser.add_argument("--manual-navigation",action="store_true")
    args = parser.parse_args()
    if args.report:
        report((SCRATCH/"attempts").glob("*/result.json"),detailed=True)
        return 0
    manifest = {row["id"]:row for row in json.loads((HERE/"rows.json").read_text())}
    if args.row not in manifest or not args.steam_build or not args.allow_pointer:
        parser.error("a manifest row, --steam-build, and an explicit --allow-pointer are required")
    return execute_row(manifest[args.row],args)


if __name__ == "__main__":
    raise SystemExit(main())
