import json
from pathlib import Path
import sys
import tempfile
import threading
import time
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from desktop import Desktop, Gate, exact_label, identity_box, stable_foreground
from harness import (
    Attempts, Synchronizer, calibration_region, checkpoint_calibration, classify_ping, inspect_owned,
    execute_listing_row, layout_key, listing_name, load_regions, measure, owned_event_nodes, probe_creation, stable_row_identity,
)
from vision import Frame, Rect, Uncertain, changed, numeric_region, numeric_value, stick_delta, trigger_fill, trigger_track


def frame(width=120, height=60, boxes=()):
    rgb = bytearray(bytes((10,10,10)) * width * height)
    for rect, value in boxes:
        for y in range(rect.y,rect.y + rect.h):
            for x in range(rect.x,rect.x + rect.w):
                i = (y * width + x) * 3
                rgb[i:i+3] = bytes((value,)*3)
    return Frame(width,height,bytes(rgb))


class StableIdentityTests(unittest.TestCase):
    def test_create_and_reuse_private_row_identity(self):
        with tempfile.TemporaryDirectory() as directory:
            scratch = Path(directory)
            with patch("harness.secrets.token_bytes", side_effect=[b"\x00abcde", b"\x01fghij"]) as rng:
                first = stable_row_identity(scratch, "dualsense-bt")
                self.assertEqual(stable_row_identity(scratch, "dualsense-bt"), first)
                other = stable_row_identity(scratch, "second-dualsense-bt")
            self.assertNotEqual(first, other)
            self.assertEqual(rng.call_count, 2)
            self.assertEqual(first[0] & 3, 2)
            self.assertEqual((scratch / "identities/dualsense-bt.bin").stat().st_mode & 0o777, 0o600)

    def test_manifest_stable_identity_is_scoped_to_the_row(self):
        with tempfile.TemporaryDirectory() as directory:
            scratch = Path(directory)
            rows = [
                {"id": "usb", "family": "dualshock4", "realization": "usb", "stable_identity": True},
                {"id": "bt", "family": "dualshock4", "realization": "bluetooth", "stable_identity": True},
            ]
            with patch("harness.secrets.token_bytes", side_effect=[b"\x00abcde", b"\x01fghij"]):
                usb = probe_creation(rows[0], scratch)
                bluetooth = probe_creation(rows[1], scratch)
            self.assertEqual(probe_creation(rows[0], scratch), usb)
            self.assertNotEqual(usb["identity"], bluetooth["identity"])
            self.assertNotIn("identity", probe_creation(
                {"family": "xbox-series", "realization": "uinput"}, scratch
            ))

    def test_priming_uses_default_idle_then_closes_without_desktop_control(self):
        row = {"id": "dualshock4-bt", "family": "dualshock4", "realization": "bluetooth",
               "stable_identity": True, "names": ["PS4 Controller"], "stimulus": "listing"}
        args = SimpleNamespace(prime_identity=True, resume=False, activate_steam=False)
        with tempfile.TemporaryDirectory() as directory:
            scratch = Path(directory)
            attempt = scratch / "attempt"
            attempt.mkdir()
            with (patch("harness.SCRATCH", scratch),
                  patch("harness.Attempts") as attempts,
                  patch("harness.Probe") as probe,
                  patch("harness.Desktop") as desktop,
                  patch("harness.probe_command", return_value=["probe"]),
                  patch("harness.subprocess.run", return_value=SimpleNamespace(returncode=0)),
                  patch("harness.wait_removed", return_value=True),
                  patch("harness.time.monotonic", return_value=10),
                  patch("harness.time.sleep") as sleep,
                  patch("builtins.print")):
                attempts.return_value.begin.return_value = attempt
                instance = probe.return_value
                instance.request.return_value = {"detail": {"owned_labels": ["test-label"]}}
                instance.process.poll.return_value = None
                instance.finish.return_value = (0, 2, [])
                self.assertEqual(execute_listing_row(row, args), 0)
                self.assertEqual([call.args[0] for call in instance.request.call_args_list],
                                 ["create", "neutral"])
                sleep.assert_called_once_with(5)
                instance.finish.assert_called_once()
                desktop.assert_not_called()
            receipt = json.loads((attempt / "result.json").read_text())
            self.assertEqual(receipt["status"], "primed")
            self.assertTrue(receipt["cleanup"]["owned_removed"])

    def test_listing_name_requires_a_unique_match(self):
        row = {"names": ["PS4 Controller"]}
        text = [("Ps4", Rect(300, 221, 14, 9)), ("Controller", Rect(320, 221, 43, 9))]
        self.assertEqual(listing_name([[("Controller", Rect(1, 1, 35, 8))], text], row), "PS4 Controller")
        self.assertIsNone(listing_name([text, text], row))
        self.assertIsNone(listing_name([], row))

    def test_invalid_saved_identity_is_not_replaced(self):
        with tempfile.TemporaryDirectory() as directory:
            scratch = Path(directory)
            path = scratch / "identities/dualsense-bt.bin"
            path.parent.mkdir()
            path.write_bytes(b"bad")
            path.chmod(0o600)
            with self.assertRaisesRegex(Uncertain, "invalid saved controller identity"):
                stable_row_identity(scratch, "dualsense-bt")
            self.assertEqual(path.read_bytes(), b"bad")


class VisualTests(unittest.TestCase):
    def test_ppm_round_trip(self):
        image = frame(boxes=[(Rect(8,9,10,11),200)])
        self.assertEqual(Frame.ppm(image.ppm_bytes()),image)

    def test_button_on_and_off(self):
        box = Rect(20,20,8,9)
        neutral = frame()
        pressed = frame(boxes=[(box,235)])
        self.assertEqual(measure("button", True, neutral, pressed, box), (True,True))
        self.assertEqual(measure("button", True, neutral, neutral, box), (False,False))
        self.assertFalse(changed(neutral,neutral,box))

    def test_stick_relative_directions(self):
        roi = Rect(5,5,100,50)
        neutral = frame(boxes=[(Rect(55,25,4,4),230)])
        for axis, value, horizontal, vertical in [
            ("stick-x",-100,-14,0), ("stick-x",100,14,0),
            ("stick-y",-100,0,-14), ("stick-y",100,0,14),
        ]:
            moved = frame(boxes=[(Rect(55+horizontal,25+vertical,4,4),230)])
            self.assertEqual(stick_delta(neutral,moved,roi), (horizontal,vertical))
            self.assertTrue(measure(axis,value,neutral,moved,roi)[1])
            self.assertFalse(measure(axis,-value,neutral,moved,roi)[1])

    def test_trigger_curve_and_stuck_zero(self):
        track = Rect(20,20,40,8)
        neutral = frame(boxes=[(track,45)])
        half = Rect(20,20,20,8)
        self.assertEqual(trigger_track(neutral,half),track)
        for value in (0,25,50,75,100,75,50,25,0):
            painted = frame(boxes=[(track,45),(Rect(20,20,value*40//100,8),235)])
            self.assertAlmostEqual(trigger_fill(neutral,painted,track),value/100)
            self.assertTrue(measure("trigger",value,neutral,painted,track)[1])
        self.assertEqual(measure("trigger",50,neutral,neutral,track),(0,False))

    def test_numeric_trigger_label_and_stuck_zero(self):
        panel = Rect(10,10,100,20)
        leading_label = Rect(14,17,12,6)
        neutral = frame(width=240,boxes=[(panel,49)])
        result = numeric_region(neutral,leading_label)
        self.assertLess(result.x + result.w, 120)
        self.assertEqual(numeric_value("0"), 0)
        self.assertEqual(numeric_value("32767\n"), 32767)
        for ambiguous in ("o", "0 32767", "32768"):
            with self.assertRaises(Uncertain):
                numeric_value(ambiguous)

    def test_calibration_does_not_need_an_ocr_label_and_map_is_layout_bound(self):
        baseline = frame(width=510, height=220)
        pressed = frame(width=510, height=220, boxes=[(Rect(477, 180, 14, 12), 235)])
        region = calibration_region(baseline, pressed, "button")
        self.assertEqual(region, Rect(469, 172, 30, 28))
        layout = layout_key({"family": "xbox-series"}, "synthetic", baseline, "Xbox 360 Controller")
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "calibration.json"
            rect = vars(region)
            path.write_text(json.dumps({**layout, "regions": {
                "A": {"rect": rect, "review": "confirmed"}, "B": {"rect": rect, "review": "pending"},
            }}))
            self.assertEqual(load_regions(path, layout), {"A": region})
            self.assertEqual(load_regions(path, {**layout, "steam": "another"}), {})
            self.assertEqual(load_regions(path, {**layout, "size": [510, 221]}), {})
            stock = layout_key({"family": "xbox-series"}, "synthetic", baseline, "Xbox Series X Controller")
            self.assertEqual(load_regions(path, stock), {})

    def test_calibration_checkpoint_can_add_a_second_control(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "calibration.json"
            layout = {"steam": "synthetic", "family": "test", "size": [510, 220]}
            checkpoint_calibration(path, layout, {"A": {"review": "pending"}})
            checkpoint_calibration(path, layout, {
                "A": {"review": "pending"}, "B": {"review": "pending"},
            })
            self.assertEqual(set(json.loads(path.read_text())["regions"]), {"A", "B"})

    def test_wii_identity_uses_reviewed_ocr_spelling(self):
        words = [[("Nintendo", Rect(13, 20, 40, 8)), ("Wil", Rect(55, 20, 16, 8)),
                  ("Remote", Rect(73, 20, 32, 8))]]
        self.assertEqual(identity_box(words, ["Nintendo Wii Remote", "Nintendo Wil Remote"]),
                         Rect(13, 20, 92, 8))
        with self.assertRaises(Uncertain):
            identity_box(words, ["Nintendo Switch Pro Controller"])

    def test_exact_ocr_miss(self):
        lines = [[("Pinq",Rect(1,1,9,8))]]
        with self.assertRaisesRegex(Uncertain,"missing or ambiguous"):
            exact_label(lines,"Ping")


class FakeProbe:
    def __init__(self):
        self.commands = []

    def request(self, name, **fields):
        self.commands.append((name,fields))
        return {"seq":len(self.commands),"committed":True,"t_ns":len(self.commands)}


class FakeWindow:
    def __init__(self):
        self.captures = 0

    def capture(self):
        self.captures += 1
        if self.captures == 1:
            return frame()
        raise Uncertain("window lost focus")


class LifecycleTests(unittest.TestCase):
    def test_window_lost_mid_step_neutralizes(self):
        probe = FakeProbe()
        result = Synchronizer(FakeWindow(),probe,None).sample(0,"LT",100)
        self.assertEqual([name for name,_ in probe.commands],["set","neutral"])
        self.assertEqual(result["verdict"],"inconclusive")
        self.assertTrue(result["terminal"])

    def test_numeric_neutral_recovery_recommits_and_checks_zero(self):
        zero = frame()
        full = frame(boxes=[(Rect(25, 20, 8, 9), 235)])

        class Window:
            def capture(self):
                return zero if len(probe.commands) != 2 else full

            def read_number(self, candidate, _):
                return 0 if candidate == zero else 32767

        probe = FakeProbe()
        sync = Synchronizer(Window(), probe, None, sleeper=lambda _: None)
        active_result = (full, True, 1, 2)
        missed_release = (None, False, None, 2)
        waits = iter((active_result, missed_release))
        sync._wait = lambda *_: next(waits)
        sample = sync.sample("RT", "RT", 100, Rect(25, 20, 8, 9), numeric=True)
        self.assertEqual([name for name, _ in probe.commands], ["set", "neutral", "neutral"])
        self.assertTrue(sample["neutral_retry"])
        self.assertEqual(sample["verdict"], "verified")
        self.assertEqual(sync.last, (zero, full))

    def test_tap_starts_capture_before_input_and_retains_pair_and_burst(self):
        class Window:
            def burst_capture(self):
                count = len(probe.commands)
                if count:
                    (seen_pressed if count == 1 else seen_released).set()
                return pressed if count == 1 else neutral

        neutral = frame()
        pressed = frame(boxes=[(Rect(25, 20, 8, 9), 235)])
        probe = FakeProbe()
        seen_pressed = threading.Event()
        seen_released = threading.Event()

        def await_frame(seconds):
            event = seen_pressed if seconds == .145 else seen_released
            self.assertTrue(event.wait(3))

        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            sample = Synchronizer(Window(), probe, root, sleeper=await_frame).tap(
                "A", "south", True, .145, None
            )
            evidence = sample["frames"]
            self.assertEqual([name for name, _ in probe.commands], ["set", "neutral"])
            self.assertEqual(sample["verdict"], "pending-review")
            self.assertEqual(Frame.ppm((root / evidence["neutral"]).read_bytes()), neutral)
            self.assertEqual(Frame.ppm((root / evidence["active"]).read_bytes()), pressed)
            self.assertEqual(Frame.ppm((root / evidence["released"]).read_bytes()), neutral)
            self.assertEqual(len(list(root.glob("A-burst-*.ppm"))), len(evidence["burst"]))
            self.assertEqual(Frame.ppm((root / evidence["burst"][sample["candidate_index"]]["file"])
                                       .read_bytes()), pressed)

    def test_guide_keeps_a_late_render_then_captures_release(self):
        neutral = frame()
        highlighted = frame(boxes=[(Rect(25, 20, 8, 9), 235)])

        class Probe(FakeProbe):
            released = None

            def request(self, name, **fields):
                if name == "neutral":
                    self.released = time.monotonic()
                return super().request(name, **fields)

        class Window:
            def burst_capture(self):
                if probe.released is not None and .10 < time.monotonic() - probe.released < .30:
                    return highlighted
                return neutral

        probe = Probe()
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            sample = Synchronizer(Window(), probe, root).tap("guide", "Guide", True, .02, None)
            self.assertEqual(Frame.ppm((root / sample["frames"]["active"]).read_bytes()), highlighted)
            self.assertEqual(Frame.ppm((root / sample["frames"]["released"]).read_bytes()), neutral)

    def test_foreground_requires_full_second_after_interruption(self):
        ticks = [0]
        checks = []

        def sleep(interval):
            self.assertEqual(interval, .1)
            ticks[0] += 1

        def check():
            checks.append(ticks[0])
            return ticks[0] != 7

        self.assertEqual(stable_foreground(check, lambda: True, 3,
                                          clock=lambda: ticks[0] / 10, sleep=sleep), 1000)
        self.assertEqual(checks, list(range(19)))

    def test_baseline_requires_two_consecutive_original_neutral_crops(self):
        region = Rect(25, 20, 8, 9)
        neutral = frame()
        stale = frame(boxes=[(region, 235)])
        outside = frame(boxes=[(Rect(90, 3, 3, 3), 235)])
        desktop = Mock()
        desktop.burst_capture.side_effect = [stale, neutral, stale, neutral, outside]
        sync = Synchronizer(desktop, FakeProbe(), None, sleeper=lambda _: None, neutral_reference=neutral)
        self.assertEqual(sync.wait_for_baseline(region), outside)
        self.assertEqual(desktop.burst_capture.call_count, 5)

    def test_dirty_baseline_never_sends_a_new_stimulus(self):
        neutral = frame()
        stale = frame(boxes=[(Rect(25, 20, 8, 9), 235)])
        desktop = Mock()
        desktop.burst_capture.return_value = stale
        probe = FakeProbe()
        sync = Synchronizer(desktop, probe, None, sleeper=lambda _: None, neutral_reference=neutral)
        with patch("harness.time.monotonic", side_effect=[0, .1, 2.1]):
            result = sync.tap("PS", "Guide", True, .145, None)
        self.assertFalse(result["baseline_verified"])
        self.assertEqual(result["verdict"], "inconclusive")
        self.assertEqual(probe.commands, [])
        self.assertFalse(result["terminal"])

    def test_failed_transition_requeries_ocr_before_retry(self):
        class FakeDesktop(Desktop):
            def __init__(self):
                self.events = []
                self.gate = Gate(Path(directory) / "STOP")
                self.sent = 0

            def await_settings_foreground(self, _):
                self.events.append("foreground")
                return 1000

            def capture(self):
                return frame()

            def ocr(self, _):
                return [[("Details", Rect(40 * (self.sent + 1), 4, 12, 7))]]

            def dispatch(self, operation, point):
                self.events.append((operation, point))
                self.sent += 1

            def screen(self, role, label):
                self.events.append(("screen", role, label))
                return None

            def focused(self):
                return True

            def await_screen(self, role, label):
                self.events.append(("await", role, label))
                if self.sent == 1:
                    raise Uncertain("expected transition did not appear")
                return frame()

            def log_receipt(self, entry):
                self.events.append(entry["outcome"])

            def save_transition(self, phrase, _):
                self.events.append(("saved", phrase))

        with tempfile.TemporaryDirectory() as directory:
            desk = FakeDesktop()
            desk.navigate("Details", "Steam Settings", "Begin Test")
            self.assertEqual(desk.events, [
                "foreground", "foreground", ("click", (46, 7)), ("await", "Steam Settings", "Begin Test"),
                "expected transition did not appear", ("screen", "Steam Settings", "Begin Test"),
                "foreground", "foreground", ("click", (86, 7)), ("await", "Steam Settings", "Begin Test"),
                "transition", ("saved", "Details"),
            ])

    def test_transient_unset_active_window_can_recover_without_activation(self):
        with tempfile.TemporaryDirectory() as directory:
            desk = Desktop.__new__(Desktop)
            desk.gate = Gate(Path(directory) / "STOP")
            desk.focused = Mock(side_effect=[False, True])
            desk.select = Mock()
            with patch("desktop.window_ids", return_value=["0x0"]), patch("desktop.time.sleep"):
                desk.restore_settings_focus()
            desk.select.assert_not_called()

    def test_paused_handoff_discards_queued_actions_and_stop_file_wins(self):
        with tempfile.TemporaryDirectory() as directory:
            stop = Path(directory)/"STOP"
            gate = Gate(stop)
            output = []
            gate.pending.append("old click")
            gate.input("pause")
            self.assertEqual(list(gate.pending),[])
            self.assertFalse(gate.send("click",output.append))
            gate.input("DONE")
            self.assertFalse(gate.send("click",output.append))
            gate.input("done")
            self.assertTrue(gate.send("click",output.append))
            stop.touch()
            self.assertFalse(gate.send("click",output.append))
            self.assertEqual(output,["click"])

    def test_owned_inventory_ignores_unrelated_hotplug(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            hid = root/"hid"
            inputs = root/"input"
            hid.mkdir()
            inputs.mkdir()
            for parent,label in ((hid/"physical","foreign-label"),(hid/"virtual","owned-label")):
                parent.mkdir()
                (parent/"uevent").write_text(f"HID_PHYS={label}\n")
            self.assertEqual(inspect_owned(["owned-label"],hid,inputs),([hid/"virtual"],[]))

    def test_owned_hid_children_are_included_when_evdev_phys_differs(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            hid_event = root / "hid" / "input" / "input12" / "event12"
            direct_event = root / "input2" / "event2"
            unrelated = root / "another-hid" / "input" / "input13" / "event13"
            for event in (hid_event, direct_event, unrelated):
                event.mkdir(parents=True)
            self.assertEqual(set(owned_event_nodes([root / "hid"], [direct_event.parent])),
                             {hid_event, direct_event})

    def test_ping_requires_ordered_pulse_and_stop(self):
        pulse = {"kind":"hid","pulse":True}
        stop = {"kind":"hid","pulse":False}
        self.assertEqual(classify_ping([stop,pulse,pulse],0,True),"pulse-only")
        self.assertEqual(classify_ping([pulse,stop],0,True),"pulse+stop")
        self.assertEqual(classify_ping([{"kind":"gap"}],0,True),"inconclusive")
        self.assertEqual(classify_ping([],2,True),"dropped")

    def test_resume_rejects_interrupted_devices_then_skips_completed(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory)
            prior = path/"example-interrupted"
            prior.mkdir()
            (prior/"owner.json").write_text(json.dumps({"labels":["fake-owned"]}))
            visible = [True]
            global_live = [False]
            attempts = Attempts(path, inspect=lambda _: ([1],[]) if visible[0] else ([],[]),
                                has_live_devices=lambda:global_live[0])
            with self.assertRaisesRegex(Uncertain,"earlier attempt"):
                attempts.begin("example",resume=True)
            visible[0] = False
            attempt = attempts.begin("example",resume=True)
            self.assertNotEqual(prior,attempt)
            (attempt/"result.json").write_text(json.dumps(
                {"row":"example","status":"completed","cleanup":{"owned_removed":True}}))
            global_live[0] = True
            with self.assertRaisesRegex(Uncertain,"virtual controller is already present"):
                attempts.begin("example",resume=True)
            global_live[0] = False
            self.assertIsNone(attempts.begin("example",resume=True))


if __name__ == "__main__":
    unittest.main()
