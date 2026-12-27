#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Does DAB find its carriers? Tries the tuning of digital-voice.py on a decoder that is only
pretended, from every distance, after noise, with signal waiting in buffers, and after a fade."""
import ast, collections, os, random

here = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(here, "digital-voice.py")) as f:
    parts = ast.parse(f.read()).body
found = [p for p in parts if isinstance(p, ast.ClassDef) and p.name == "DabTuning"]
exec(compile(ast.Module(found, []), "digital-voice.py", "exec"))

PATIENCE = 400  # reports, 40 seconds


class Pretended:
    """Says what the real one says, but `late` frames wait before it at first, shifted long ago."""

    def __init__(self, distance_hz, late):
        self.distance_hz, self.tuning, self.good = distance_hz, DabTuning(), 0
        self.waiting, self.steps = collections.deque([0.0] * late), 0

    def step(self, signal):
        # It works five times as fast as the frames come, until none waits.
        self.steps += 1
        if not self.waiting or self.steps % 5 == 0:
            self.waiting.append(self.tuning.off_hz)
        away = self.waiting.popleft() + self.distance_hz
        coarse, fine = round(away / 1000), away - round(away / 1000) * 1000 + random.gauss(0, 4)
        if not signal:
            coarse, fine = random.randint(-14, 14), random.gauss(0, 15)
        reads = signal and coarse == 0 and abs(fine) < 80
        self.good = self.good + 1 if reads else 0
        if self.good == 1:
            self.tuning.read()
        if self.good >= 14:  # ten to lock, four to fill it
            self.tuning.flowing = True
        # It is silent about being one carrier off. That was what kept DAB from starting.
        self.tuning.report(*((coarse, None) if abs(coarse) > 1 else (None, fine)))
        return self.good >= 14

    def lock(self):
        return next((n for n in range(PATIENCE) if self.step(True)), None)


for seed in range(5):
    random.seed(seed)
    for distance_hz in range(-1400, 1401, 100):
        for noise in (0, 30, 300):
            for late in (0, 12, 25):
                case = f"{distance_hz} Hz away, {noise} of noise, {late} late, seed {seed}"
                radio = Pretended(distance_hz, late)
                for _ in range(noise):
                    radio.step(False)
                assert radio.lock() is not None, f"no lock: {case}"
                kept = sum(radio.step(True) for _ in range(200))
                assert kept > 150, f"lost again: {case}"
                for _ in range(300):
                    radio.step(False)
                radio.waiting.extend([radio.tuning.off_hz] * late)
                assert radio.lock() is not None, f"no lock after a fade: {case}"
print("DAB finds its carriers")
