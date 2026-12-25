"""Weather satellites: raw signal in, lines of pictures out.

    pictures.py meteor|elektro <signal >lines

Takes I/Q as 32-bit floats on standard input, at the rate below. Prints one
line of JSON for each line of a picture:

    {"id": 1, "line": 0, "width": 1568, "rgb": "<base64>"}

SatDump does the receiving. For Meteor it writes down the frames it gets, and
the pictures are made from those again and again while the pass goes on. Elektro
sends each picture in pieces, so one is shown when all of it has arrived.
"""

import base64
import json
import os
import queue
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

import numpy
from PIL import Image

MODES = {
    "meteor": {"pipeline": "meteor_m2-x_lrpt", "rate": 144_000, "symbols": 72_000, "hz": 137_900_000},
    "elektro": {"pipeline": "elektro_lrit", "rate": 600_000, "symbols": 294_000, "hz": 1_691_000_000},
}
# SatDump holds itself to the rate it is told and never makes up for a pause. So
# it is told that everything goes a little faster than it does.
HURRY = 1.25
FRAME = 1024
# Fifteen minutes is the longest pass there is; this is twice that.
LONGEST_PASS = 16 * 1024 * 1024
LOOK_EVERY = 15
# So long without a frame, and the satellite is gone.
GONE = 60
# The newest lines may still be missing one of their colors.
UNSURE = 16
# A browser takes them one by one, so they must not come all at once.
LINES_PER_SECOND = 12
WIDEST, TALLEST = 1568, 4000
# Of an Elektro picture, which is far larger than any screen.
SHOWN = 1000
OLD = 600
# Ends by itself before this, and starts afresh.
LONGEST_RUN = 6 * 3600
# Seconds to finish once the signal has ended, as long as the other programs get.
LAST_WORDS = 3

# Without this it looks for orbits on the Internet, and waits ten seconds for an answer.
ALONE = ["--tle_override", "none"]
QUIET = {"stdin": subprocess.DEVNULL, "stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}

Image.MAX_IMAGE_PIXELS = 40_000_000


class Input(threading.Thread):
    """Passes the signal on without ever holding up whoever sends it."""

    def __init__(self, rate, pipe):
        super().__init__(daemon=True)
        self.ended = threading.Event()
        self.pipe = pipe
        # A fifth of a second in each, twenty seconds in all.
        self.size = rate // 5 * 8
        self.waiting = queue.Queue(100)
        threading.Thread(target=self.pass_on, daemon=True).start()

    def run(self):
        while len(block := sys.stdin.buffer.read(self.size)) == self.size:
            try:
                self.waiting.put_nowait(block)
            except queue.Full:
                pass
        # Nobody may be there any more to read what is left.
        signal.alarm(LAST_WORDS)
        self.ended.set()

    def pass_on(self):
        try:
            with open(self.pipe, "wb", buffering=0) as pipe:
                while True:
                    left = memoryview(self.waiting.get())
                    while left:
                        left = left[pipe.write(left):]
        except OSError:
            self.ended.set()


class Output:
    def __init__(self):
        self.id = 0
        self.next = time.monotonic()

    def new(self):
        self.id += 1

    def lines(self, first, rgb):
        for number, row in enumerate(rgb, first):
            time.sleep(max(0, self.next - time.monotonic()))
            self.next = max(self.next, time.monotonic() - 1) + 1 / LINES_PER_SECOND
            line = {"id": self.id, "line": number, "width": len(row), "rgb": base64.b64encode(row.tobytes()).decode()}
            print(json.dumps(line), flush=True)


def spread(channel, low, high):
    """What the satellite measured, over the whole range from dark to light."""
    return ((channel.astype(numpy.float32) - low) / (high - low)).clip(0, 1) * 255


def meteor_picture(folder):
    """Clouds and land by day, the warmth of both by night. None when there is none yet."""
    channels = {}
    for n in range(1, 7):
        file = folder / f"MSU-MR-{n}.png"
        if file.exists():
            channels[n] = numpy.asarray(Image.open(file).convert("L"))[:TALLEST, :WIDEST]
    tall = min((len(c) for c in channels.values()), default=0)
    channels = {n: c[:tall] for n, c in channels.items()}
    if not tall:
        return None
    if 1 in channels and 2 in channels:
        red = green = spread(channels[2], 20, 180)
        blue = spread(channels[1], 20, 180)
        # At night these two are black. The warm picture is dark where it is warm.
        warm = channels.get(5, channels.get(4))
        if warm is not None:
            night = (numpy.maximum(channels[1], channels[2]).mean(axis=1, keepdims=True) < 20)
            gray = spread(warm, 20, 130)
            red, green, blue = (numpy.where(night, gray, c) for c in (red, green, blue))
        return numpy.dstack([red, green, blue]).astype(numpy.uint8)
    n = next(iter(channels))
    gray = spread(channels[n], 20, 180)
    return numpy.dstack([gray] * 3).astype(numpy.uint8)


def meteor_look(frames, work):
    """Have SatDump make pictures of the frames so far."""
    source, out = work / "pass.cadu", work / "pass"
    source.write_bytes(frames)
    subprocess.run(["rm", "-rf", out], check=False)
    made = out / "MSU-MR" / "product.cbor"
    program = subprocess.Popen(["satdump", MODES["meteor"]["pipeline"], "cadu", source, out, *ALONE], **QUIET)
    # It writes this last. What it does afterwards, maps and more colors, takes long and isn't used.
    end = time.monotonic() + 60
    while time.monotonic() < end and program.poll() is None and not (made.exists() and made.stat().st_size):
        time.sleep(0.1)
    program.kill()
    program.wait()
    return meteor_picture(out / "MSU-MR")


class Meteor:
    def __init__(self, work, output):
        self.file = work / "live" / f"{MODES['meteor']['pipeline']}.cadu"
        self.work, self.output = work, output
        self.began = self.seen = self.shown = 0
        self.news = self.looked = time.monotonic()

    def look(self, last):
        now = time.monotonic()
        size = self.file.stat().st_size // FRAME * FRAME if self.file.exists() else 0
        if size > self.seen:
            self.seen, self.news = size, now
        have = self.seen - self.began
        over = last or now - self.news > GONE or have > LONGEST_PASS
        if not have or not over and now - self.looked < LOOK_EVERY:
            return
        self.looked = now
        with open(self.file, "rb") as file:
            file.seek(self.began)
            frames = file.read(min(have, 2 * LONGEST_PASS))
        picture = meteor_look(frames, self.work)
        ready = 0 if picture is None else len(picture) - (0 if over else UNSURE)
        if ready > self.shown:
            if not self.shown:
                self.output.new()
            self.output.lines(self.shown, picture[self.shown:ready])
            self.shown = ready
        if over:
            self.began, self.shown = self.seen, 0


class Elektro:
    def __init__(self, work, output):
        self.folder, self.output, self.done = work / "live" / "IMAGES", output, set()

    def look(self, last):
        for file in sorted(self.folder.rglob("*.png")):
            try:
                age = time.time() - file.stat().st_mtime
                # SatDump mixes colors from these for a while. Then the room is needed.
                if age > OLD:
                    file.unlink()
                if file in self.done or not last and age < 3:
                    continue
                self.done.add(file)
                picture = Image.open(file)
                # A mixture of one channel is that channel once more.
                if file.name.startswith("msu_gs_") and len(picture.getbands()) < 3:
                    continue
                picture = eight_bits(picture)
                picture.thumbnail((SHOWN, SHOWN))
            except (OSError, ValueError, Image.DecompressionBombError):
                continue
            self.output.new()
            self.output.lines(0, numpy.asarray(picture))


def eight_bits(picture):
    if picture.mode.startswith("I"):
        picture = Image.fromarray((numpy.asarray(picture).astype(numpy.uint32) >> 8).astype(numpy.uint8))
    return picture.convert("RGB")


def main():
    mode = MODES[sys.argv[1]]
    work = Path(tempfile.mkdtemp(prefix="satellite-"))
    pipe = work / "signal"
    os.mkfifo(pipe)
    command = ["satdump", "live", mode["pipeline"], work / "live", "--source", "file", "--file_path", pipe]
    command += ["--baseband_type", "f32", "--frequency", str(mode["hz"]), *ALONE]
    command += ["--samplerate", str(int(mode["rate"] * HURRY)), "--symbolrate", str(int(mode["symbols"] * HURRY))]
    receiver = subprocess.Popen(command, **QUIET)
    source = Input(mode["rate"], pipe)
    source.start()
    watcher = (Meteor if sys.argv[1] == "meteor" else Elektro)(work, Output())
    end = time.monotonic() + LONGEST_RUN
    while not source.ended.wait(1) and receiver.poll() is None and time.monotonic() < end:
        watcher.look(False)
    # Asked nicely, it writes down what it still has.
    receiver.send_signal(signal.SIGINT)
    try:
        receiver.wait(LAST_WORDS)
    except subprocess.TimeoutExpired:
        receiver.kill()
    watcher.look(True)


if __name__ == "__main__":
    main()
