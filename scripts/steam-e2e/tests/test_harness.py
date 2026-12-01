import json
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from desktop import Gate, exact_label
from harness import Attempts, Synchronizer, classify_ping, inspect_owned, measure
from vision import Frame, Rect, Uncertain, changed, numeric_region, numeric_value, stick_delta, trigger_fill, trigger_track


def frame(width=120, height=60, boxes=()):
    rgb = bytearray(bytes((10,10,10)) * width * height)
    for rect, value in boxes:
        for y in range(rect.y,rect.y + rect.h):
            for x in range(rect.x,rect.x + rect.w):
                i = (y * width + x) * 3
                rgb[i:i+3] = bytes((value,)*3)
    return Frame(width,height,bytes(rgb))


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
