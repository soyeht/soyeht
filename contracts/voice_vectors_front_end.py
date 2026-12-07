"""The cases of voice-front-end.json, written from the rules of docs/contracts/20-voice-loop.md (section 4).

`voice_vectors.py` lays them out. The cases are written for the values of `x-clientPolicy.voice`
(a frame of 512 samples at 16 kHz, a window of 8 seconds, and the four numbers of the loudness detector).
Samples are not written out: a case names segments, which every client expands the same way, and a
level that depends on a sine or on the detector's arithmetic is computed here in double precision,
so a client that reads floats passes within `tolerance`.
"""

import json
import math

FRAME = 512
WINDOW = 8 * 16000
MARGIN_DB, SPAN_DB, RISE_DB, SILENCE_DB = 6.0, 12.0, 0.05, -60.0
TOLERANCE = 1e-4


def constant(value, count):
    return {"constant": value, "count": count}


def alternating(value, count):
    return {"alternating": value, "count": count}


def sine(amplitude, step, count):
    return {"sine": {"amplitude": amplitude, "step": step}, "count": count}


def ramp(start, step, count):
    return {"ramp": {"start": start, "step": step}, "count": count}


def expand(segments):
    out = []
    for segment in segments:
        n = segment["count"]
        if "constant" in segment:
            out += [segment["constant"]] * n
        elif "alternating" in segment:
            a = segment["alternating"]
            out += [a if i % 2 == 0 else -a for i in range(n)]
        elif "sine" in segment:
            s = segment["sine"]
            out += [s["amplitude"] * math.sin(i * s["step"]) for i in range(n)]
        else:
            r = segment["ramp"]
            out += [r["start"] + i * r["step"] for i in range(n)]
    return out


def rms(samples):
    return math.sqrt(sum(x * x for x in samples) / len(samples)) if samples else 0.0


def rounded(value):
    return round(value, 6)


def frames_of(samples):
    return [samples[i:i + FRAME] for i in range(0, len(samples) - FRAME + 1, FRAME)]


class Energy:
    """The loudness detector of section 4, in double precision."""

    def __init__(self):
        self.floor = None

    def probability(self, frame):
        level = 20 * math.log10(max(rms(frame), 1e-6))
        floor = min(level, (level if self.floor is None else self.floor) + RISE_DB)
        self.floor = floor
        if level <= SILENCE_DB:
            return 0.0
        return min(max((level - floor - MARGIN_DB) / SPAN_DB, 0.0), 1.0)


frames = []


def fr(name, segments, chunks, expect_levels=None):
    samples = expand(segments)
    expect = [{"at": (i + 1) * 32, "level": rounded(rms(f))} for i, f in enumerate(frames_of(samples))]
    frames.append({"name": name, "segments": segments, "chunks": chunks, "expect": expect})


fr("a constant frame is one frame, at the time its audio ended, as loud as its value", [constant(0.5, 512)], [512])
fr("a frame is complete only with all its samples", [constant(0.25, 700)], [100, 300, 300])
fr("the samples left over join the next chunk", [constant(0.25, 700), constant(0.5, 372)], [100, 600, 372])
fr("an alternating frame is as loud as its swing", [alternating(0.1, 1024)], [1024])
fr("silence is level 0", [constant(0.0, 512)], [512])
fr("a sine is as loud as its amplitude over the root of two", [sine(0.3, 0.2, 512)], [512])
fr("the end of each frame follows the samples counted", [constant(0.2, 2560)], [2560])
fr("the way the samples are cut into chunks does not change the frames", [constant(0.2, 2560)], [1, 511, 512, 7, 2000])

energy = []


def en(name, segments):
    detector = Energy()
    expect = [rounded(detector.probability(f)) for f in frames_of(expand(segments))]
    energy.append({"name": name, "segments": segments, "expect": expect})


en("a room is not speech", [alternating(0.002, 512 * 20)])
en("a voice louder than the room is speech and the room after it is not",
   [alternating(0.002, 512 * 20), sine(0.3, 0.2, 512), alternating(0.002, 512)])
en("a room that gets louder is followed at a pace, not at once",
   [alternating(0.002, 512 * 5), alternating(0.004, 512 * 6)])
en("a voice that goes on is speech for a while and the room estimate follows it up",
   [alternating(0.002, 512 * 3), sine(0.1, 0.2, 512 * 40)])
en("digital silence is not speech", [constant(0.0, 512 * 3)])
en("a sound below the silence floor is not speech whatever the room", [constant(0.0000005, 512 * 2)])

windows = []


def win(name, segments):
    samples = expand(segments)
    whole = samples[: len(samples) // FRAME * FRAME]
    kept = whole[-WINDOW:]
    windows.append({
        "name": name, "segments": segments,
        "expect": {"length": len(kept), "first": kept[0] if kept else None, "last": kept[-1] if kept else None},
    })


win("less than a frame holds nothing", [ramp(1, 1, 300)])
win("the window is what was completed in frames", [ramp(1, 1, 48000)])
win("the window is the last eight seconds, oldest first", [ramp(1, 1, 144000)])
win("a stream of exactly eight seconds of frames is all of it", [ramp(1, 1, WINDOW)])

padded = []


def pad(name, count):
    padded.append({
        "name": name, "count": count,
        "expect": {
            "length": WINDOW, "zeros": max(WINDOW - count, 0),
            "first": 1 + max(count - WINDOW, 0) if count else None, "last": count if count else None,
        },
    })


pad("a short turn has zeros in front and its newest audio last", 3)
pad("a turn of exactly eight seconds is not padded", WINDOW)
pad("a longer turn keeps its last eight seconds", 200000)
pad("an empty turn is all zeros", 0)

fallback = []
stream_1 = [constant(0.3, 512 * 3)]
fallback.append({
    "name": "a model that fails is replaced by loudness for the rest of the stream and trusted again at the next",
    "model": [0.9, "fail", 0.7, 0.6],
    "streams": [
        {"segments": stream_1, "expect": [0.9, 0.0, 0.0], "failureAt": 1},
        {"segments": [constant(0.3, 512 * 2)], "expect": [0.7, 0.6], "failureAt": None},
    ],
})
detector = Energy()
loud = [constant(0.001, 512 * 2), constant(0.3, 512)]
expected = [rounded(detector.probability(f)) for f in frames_of(expand(loud))]
fallback.append({
    "name": "the loudness detector starts at the frame the model failed on",
    "model": [0.5, "fail"],
    "streams": [{"segments": loud, "expect": [0.5] + expected[1:], "failureAt": 1}],
})
fallback.append({
    "name": "a model that fails on its first frame never answers in that stream",
    "model": ["fail", 0.9],
    "streams": [{"segments": [constant(0.3, 512 * 2)], "expect": [0.0, 0.0], "failureAt": 0}],
})

probabilities = [
    {"name": "0 is a probability", "value": 0.0, "valid": True},
    {"name": "1 is a probability", "value": 1.0, "valid": True},
    {"name": "a number between is a probability", "value": 0.5, "valid": True},
    {"name": "a number below 0 is a model that went wrong", "value": -0.0001, "valid": False},
    {"name": "a number above 1 is a model that went wrong", "value": 1.0001, "valid": False},
    {"name": "not a number is a model that went wrong", "value": "nan", "valid": False},
    {"name": "infinity is a model that went wrong", "value": "inf", "valid": False},
]

envelope = []


def ev(name, segments, rate, position):
    samples = expand(segments)
    start = int(position * rate) if rate > 0 and position >= 0 else None
    level = 0.0
    if start is not None:
        window = max(1, int(0.032 * rate))
        part = samples[start:start + window]
        level = rms(part)
    envelope.append({"name": name, "segments": segments, "sampleRate": rate, "position": position,
                     "level": rounded(level)})


half = [constant(0.0, 1600), constant(0.5, 1600)]
ev("the envelope of silence is 0", half, 16000, 0.0)
ev("the envelope is the loudness of 32 ms from the position", half, 16000, 0.11)
ev("the envelope outside the audio is 0", half, 16000, 5.0)
ev("a position before the audio is 0", half, 16000, -1.0)
ev("no audio has no envelope", [], 16000, 0.0)
ev("a sample rate of 0 has no envelope", half, 0, 0.0)


def lines_of(items, indent=4):
    return ",\n".join(" " * indent + json.dumps(i, ensure_ascii=False) for i in items)


out = '{\n'
out += '  "policy": "x-clientPolicy.voice",\n'
out += f'  "tolerance": {TOLERANCE},\n'
out += '  "frames": [\n' + lines_of(frames) + '\n  ],\n'
out += '  "energy": [\n' + lines_of(energy) + '\n  ],\n'
out += '  "window": [\n' + lines_of(windows) + '\n  ],\n'
out += '  "paddedTurn": [\n' + lines_of(padded) + '\n  ],\n'
out += '  "fallback": [\n' + lines_of(fallback) + '\n  ],\n'
out += '  "probabilities": [\n' + lines_of(probabilities) + '\n  ],\n'
out += '  "envelope": [\n' + lines_of(envelope) + '\n  ]\n}\n'
TEXT = out
