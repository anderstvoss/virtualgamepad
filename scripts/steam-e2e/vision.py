"""Conservative, theme-dependent measurements on RGB screenshots."""
from dataclasses import dataclass
import re
from statistics import median


class Uncertain(RuntimeError):
    """The available visual evidence does not establish a reading."""


@dataclass(frozen=True)
class Rect:
    x: int
    y: int
    w: int
    h: int

    @property
    def center(self):
        return self.x + self.w // 2, self.y + self.h // 2

    def near(self, other, radius):
        x, y = self.center
        a, b = other.center
        return (x - a) ** 2 + (y - b) ** 2 <= radius ** 2


@dataclass(frozen=True)
class Frame:
    w: int
    h: int
    rgb: bytes

    @classmethod
    def ppm(cls, data):
        header = re.match(rb"P6\s+(\d+)\s+(\d+)\s+255\r?\n", data)
        if not header:
            raise Uncertain("unsupported screenshot format")
        w, h = map(int, header.groups())
        rgb = data[header.end():]
        if len(rgb) != w * h * 3:
            raise Uncertain("incomplete screenshot")
        return cls(w, h, rgb)

    def ppm_bytes(self):
        return f"P6\n{self.w} {self.h}\n255\n".encode() + self.rgb

    def crop(self, rect):
        rect = expanded(rect, 0, self)
        rows = []
        for y in range(rect.y, rect.y + rect.h):
            start = (y*self.w + rect.x)*3
            rows.append(self.rgb[start:start + rect.w*3])
        return Frame(rect.w, rect.h, b"".join(rows))

    def pixel(self, x, y):
        offset = (y * self.w + x) * 3
        return tuple(self.rgb[offset:offset + 3])


def changed(before, after, region=None, threshold=20):
    if (before.w, before.h) != (after.w, after.h):
        raise Uncertain("window changed size during measurement")
    rect = region or Rect(0, 0, before.w, before.h)
    points = set()
    for y in range(max(0, rect.y), min(before.h, rect.y + rect.h)):
        a = max(0, rect.x)
        b = min(before.w, rect.x + rect.w)
        left = (before.w * y + a) * 3
        right = (before.w * y + b) * 3
        previous = before.rgb[left:right]
        current = after.rgb[left:right]
        if previous == current:
            continue
        for i in range(0, len(previous), 3):
            if max(abs(previous[i+j] - current[i+j]) for j in range(3)) >= threshold:
                points.add((a + i // 3, y))
    return points


def bounds(points):
    if not points:
        raise Uncertain("no highlighted pixels")
    xs, ys = zip(*points)
    return Rect(min(xs), min(ys), max(xs) - min(xs) + 1, max(ys) - min(ys) + 1)


def expanded(rect, pixels, frame):
    x = max(0, rect.x - pixels)
    y = max(0, rect.y - pixels)
    right = min(frame.w, rect.x + rect.w + pixels)
    bottom = min(frame.h, rect.y + rect.h + pixels)
    return Rect(x, y, right-x, bottom-y)


def components(points):
    remaining = set(points)
    results = []
    while remaining:
        seed = remaining.pop()
        group = {seed}
        queue = [seed]
        while queue:
            x, y = queue.pop()
            for point in ((x-1,y), (x+1,y), (x,y-1), (x,y+1)):
                if point in remaining:
                    remaining.remove(point)
                    group.add(point)
                    queue.append(point)
        if len(group) >= 4:
            results.append(group)
    return sorted(results, key=len, reverse=True)


def centroid(points):
    if not points:
        raise Uncertain("stick marker could not be separated")
    x, y = zip(*points)
    return sum(x) / len(x), sum(y) / len(y)


def stick_delta(before, after, region):
    points = changed(before, after, region)
    dark = {p for p in points if sum(after.pixel(*p)) + 25 < sum(before.pixel(*p))}
    light = {p for p in points if sum(after.pixel(*p)) > sum(before.pixel(*p)) + 25}
    old_x, old_y = centroid(dark)
    new_x, new_y = centroid(light)
    return new_x-old_x, new_y-old_y


def trigger_track(baseline, mark):
    """Recover horizontal travel from the neutral track, independently of peak stimulus."""
    if mark.w <= mark.h:
        raise Uncertain("trigger fill has no distinguishable horizontal track")
    choices = []
    for y in range(mark.y + mark.h // 4, mark.y + 3 * mark.h // 4 + 1):
        color = baseline.pixel(mark.x + mark.w // 2, y)
        def same(x):
            sample = baseline.pixel(x, y)
            return max(abs(a-b) for a,b in zip(color,sample)) <= 5
        x = mark.x + mark.w // 2
        left = right = x
        while left and same(left-1):
            left -= 1
        while right+1 < baseline.w and same(right+1):
            right += 1
        if abs(left-mark.x) <= 5 and mark.w-3 <= right-left+1 <= baseline.w//2:
            choices.append((left,right))
    if len(choices) < 3:
        raise Uncertain("neutral trigger track could not be measured")
    start = int(median([item[0] for item in choices]))
    stop = int(median([item[1] for item in choices]))
    return Rect(start, mark.y, stop-start+1, mark.h)


def trigger_fill(before, after, track):
    points = changed(before, after, track)
    counts = {}
    for x, _ in points:
        counts[x] = counts.get(x, 0) + 1
    columns = [x for x, count in counts.items() if count >= max(2, track.h//2)]
    if columns and min(columns)-track.x > 3:
        raise Uncertain("trigger fill did not start at the calibrated origin")
    return len(columns) / track.w


def numeric_region(frame, label):
    """Find the value area at the right edge of a numeric settings row."""
    ends = []
    for y in (label.y - 4, label.y - 2, label.y + label.h + 2, label.y + label.h + 4):
        if not 0 <= y < frame.h:
            continue
        start = label.x + label.w + 6
        cap = frame.w // 2 if label.x < frame.w // 2 else frame.w
        color = frame.pixel(start, y)
        right = start
        while right + 1 < cap:
            if max(abs(a-b) for a,b in zip(color,frame.pixel(right+1,y))) > 5:
                break
            right += 1
        if right - start >= 75 and right + 1 < cap:
            ends.append(right)
    if len(ends) < 2:
        raise Uncertain("numeric trigger field boundaries are unverified")
    right = int(median(ends))
    width = min(110, right - label.x - label.w - 8)
    if width < 32:
        raise Uncertain("numeric trigger field is too narrow")
    return Rect(right - width, label.y - 6, width, label.h + 12)


def numeric_value(text):
    value = text.strip()
    if not re.fullmatch(r"\d{1,5}", value) or int(value) > 32767:
        raise Uncertain("exact trigger number could not be read")
    return int(value)
