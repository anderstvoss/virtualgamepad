#!/usr/bin/env bash
# Capture a privacy-filtered Steam controller listing failure while the pad is live.
set -euo pipefail
umask 077

exec python3 - "$@" <<'PY'
import argparse
from collections import deque
from datetime import datetime, timezone
import json
from pathlib import Path
import re
import subprocess

parser = argparse.ArgumentParser(description="Capture a Steam type-147 failure")
parser.add_argument("hidraw", type=Path, help="failing /dev/hidrawN node")
parser.add_argument("--since", help="wall time of the last UHID load, or boot if omitted")
parser.add_argument("--output", type=Path, default=Path("target/steam-e2e/147-rootcause"))
parser.add_argument("--webhelper-log", type=Path,
                    default=Path.home() / ".local/share/Steam/logs/webhelper_js.txt")
args = parser.parse_args()
if not re.fullmatch(r"/dev/hidraw\d+", str(args.hidraw)):
    parser.error("expected /dev/hidrawN")
raw = Path("/sys/class/hidraw") / args.hidraw.name
if not raw.is_dir():
    parser.error("the hidraw node must still be live")
parent = (raw / "device").resolve(strict=True)
hid_id = r"[0-9A-Fa-f]{4}:[0-9A-Fa-f]{4}:[0-9A-Fa-f]{4}\.[0-9A-Fa-f]{4,}"
if not re.fullmatch(hid_id, parent.name):
    parser.error("could not identify the HID parent")
output = args.output / datetime.now(timezone.utc).strftime("snapshot-%Y%m%dT%H%M%S.%fZ")
output.mkdir(parents=True, mode=0o700)


def write(name, data):
    (output / name).write_text(json.dumps(data, indent=2) + "\n")


def command(*argv):
    try:
        result = subprocess.run(argv, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                timeout=8, check=False)
        return result.returncode, result.stdout.split(b"\n")
    except (OSError, subprocess.TimeoutExpired):
        return None, []


def string_class(value):
    try:
        value.decode("utf-8")
        utf8 = True
    except UnicodeDecodeError:
        utf8 = False
    return {"bytes": len(value), "ascii": value.isascii() or not value,
            "valid_utf8": utf8, "contains_nul": b"\0" in value}


def properties(rows):
    result = {}
    for row in rows:
        key, _, value = row.removeprefix(b"E: ").partition(b"=")
        if key in {b"HID_NAME", b"HID_UNIQ"}:
            result[key.decode()] = string_class(value)
        elif re.fullmatch(rb"[0-9A-Fa-f:/]+", value) and key in {
            b"HID_ID", b"MAJOR", b"MINOR", b"PRODUCT",
        }:
            result[key.decode()] = value.decode()
        elif key in {b"DEVNAME", b"DRIVER", b"SUBSYSTEM"} and re.fullmatch(
            rb"(?:/dev/hidraw\d+|hidraw|hid|(?:hid[-_])?(?:playstation|nintendo|generic))",
            value,
        ):
            result[key.decode()] = value.decode()
    return result


def process_info():
    status, rows = command("ps", "-eo", "pid=,ppid=,lstart=,comm=")
    processes = {}
    for row in rows:
        fields = row.decode(errors="replace").split(None, 7)
        if len(fields) == 8:
            pid, ppid, *started, comm = fields
            processes[pid] = {"pid": int(pid), "ppid": int(ppid),
                              "start": " ".join(started), "comm": comm}
    out = []
    for proc in processes.values():
        if proc["comm"] not in {"steam", "steam.sh", "steamwebhelper"}:
            continue
        proc["parent"] = processes.get(str(proc["ppid"]), {}).get("comm")
        proc_dir = Path("/proc") / str(proc["pid"])
        try:
            proc["NoNewPrivs"] = next(
                (line.split()[-1] for line in (proc_dir / "status").read_text().splitlines()
                 if line.startswith("NoNewPrivs:")), None
            )
            proc["locale"] = {}
            for entry in (proc_dir / "environ").read_bytes().split(b"\0"):
                key, _, value = entry.partition(b"=")
                if re.fullmatch(rb"LANG|LC_[A-Z_]+", key):
                    proc["locale"][key.decode()] = (
                        value.decode() if re.fullmatch(rb"[A-Za-z0-9_.@-]{0,80}", value)
                        else string_class(value)
                    )
        except OSError:
            proc["proc_read_incomplete"] = True
        out.append(proc)
    return {"ps_status": status, "processes": out}


write("boot.json", {"boot_id": Path("/proc/sys/kernel/random/boot_id").read_text().strip()})
write("steam-processes.json", process_info())
status, rows = command("lsmod")
modules = {"uhid", "uinput", "hid_playstation", "hid_nintendo", "hid_generic"}
write("modules.json", {"lsmod_status": status, "rows": [
    row.decode() for row in rows if row.split() and row.split()[0].decode() in modules
]})
write("device-ids.json", {"hid": parent.name, "hidraw": args.hidraw.name,
                         "input": sorted(p.name for p in (parent / "input").glob("input*")
                                         if re.fullmatch(r"input\d+", p.name))})
for name, path in (("hidraw", raw), ("hid-parent", parent)):
    status, rows = command("udevadm", "info", "--query=property", "--path", str(path.resolve()))
    try:
        uevent = properties((path / "uevent").read_bytes().split(b"\n"))
    except OSError:
        uevent = None
    write(name + ".json", {"udevadm_status": status,
                          "udevadm": properties(rows), "uevent": uevent})

# Keep timestamps and kernel-assigned IDs only. Kernel and Steam text can embed
# serials, addresses, names, GUIDs, and raw reports alongside other fields.
dmesg_args = ["dmesg", "--time-format", "iso"]
journal_args = ["journalctl", "-k", "-b", "-o", "short-iso", "--no-pager"]
if args.since:
    dmesg_args += ["--since", args.since]
    journal_args += ["--since", args.since]
status, rows = command(*dmesg_args)
source = "dmesg"
if status != 0:
    journal_status, rows = command(*journal_args)
    source = "kernel journal" if journal_status == 0 and rows != [b""] else "unavailable"
kernel = []
for row in rows:
    line = row.decode(errors="replace")
    timestamp = re.match(r"[\[ ]*(\d{4}-\d\d-\d\dT[0-9:.+\-,]+)", line)
    ids = re.findall(rf"\b(?:{hid_id}|hidraw\d+|input\d+)\b", line)
    module_event = re.search(r"\buhid:\s*(?:loaded|unloaded|registered|unregistered)\b", line)
    if timestamp and (ids or module_event):
        kernel.append({"time": timestamp[1], "ids": ids,
                       "uhid_event": module_event[0] if module_event else None})
write("kernel.json", {"source": source, "dmesg_status": status, "since": args.since,
                      "events": kernel})

web = []
try:
    with args.webhelper_log.open("rb") as log:
        for row in deque(log, maxlen=50):
            stamp = re.match(rb"\[?(\d{4}-\d\d-\d\d[ T]\d\d:\d\d:\d\d)", row)
            web.append({"time": stamp[1].decode() if stamp else None,
                        "type_147": bool(re.search(rb"message body of type 147\b", row)),
                        "decoder_error": b"Decoder hit an error" in row,
                        "line": string_class(row.removesuffix(b"\n"))})
    log_available = True
except OSError:
    log_available = False
write("webhelper-tail.json", {"available": log_available, "lines": web})
print(output)
PY
