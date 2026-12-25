"""Makes the signal of an Elektro-L satellite sending one picture, for tests.

    test-signal.py RATE f32|i16 >signal

Written from the published standards (CCSDS 131.0, 132.0, 133.0 and the LRIT/HRIT
Global Specification), because nobody seems to offer a recording. It says how
the parts fit together, not how the satellite's real signal looks.
"""

import io
import sys

import numpy
from PIL import Image

SYMBOLS = 294_000
WIDE, TALL, SEGMENTS = 2784, 464, 6
NAME = "L-000-GOMS3_-GOMS3_4_____-00_9_____-{:06}___-202401020300-C_"


def crc(data):
    value = 0xFFFF
    for byte in data:
        value ^= byte << 8
        for _ in range(8):
            value = (value << 1 ^ 0x1021 if value & 0x8000 else value << 1) & 0xFFFF
    return value


class ReedSolomon:
    """255 bytes of which 32 are for repair, in the dual basis of the standard."""

    def __init__(self):
        self.exp, self.log = [0] * 510, [0] * 256
        x = 1
        for i in range(255):
            self.exp[i] = self.exp[i + 255] = x
            self.log[x] = i
            x = x << 1 ^ (0x187 if x & 0x80 else 0)
        parts = (0x7B, 0xAF, 0x99, 0xFA, 0x86, 0xEC, 0xEF, 0x8D)
        self.dual = [0] * 256
        for i in range(256):
            for bit, part in enumerate(parts):
                self.dual[i] ^= part if i >> bit & 1 else 0
        self.plain = [self.dual.index(i) for i in range(256)]
        poly = [1]
        for i in range(32):
            root = self.exp[11 * (112 + i) % 255]
            poly = [a ^ self.times(b, root) for a, b in zip(poly + [0], [0] + poly)]
        self.poly = poly[1:]

    def times(self, a, b):
        return self.exp[self.log[a] + self.log[b]] if a and b else 0

    def parity(self, data):
        rest = [0] * 32
        for byte in data:
            first = self.plain[byte] ^ rest[0]
            rest = [r ^ self.times(p, first) for r, p in zip(rest[1:] + [0], self.poly)]
        return [self.dual[r] for r in rest]


def picture():
    """A round Earth with stripes, and a corner that tells up from down."""
    y, x = numpy.mgrid[0 : TALL * SEGMENTS, 0:WIDE]
    far = numpy.hypot(x - WIDE / 2, y - TALL * SEGMENTS / 2) / (WIDE / 2)
    gray = numpy.where(far < 0.95, 90 + 80 * numpy.sin(y / 60 + x / 200), 0)
    gray[:200, :400] = 240
    return gray.astype(numpy.uint8)


def files():
    whole = picture()
    for n in range(SEGMENTS):
        jpeg = io.BytesIO()
        Image.fromarray(whole[n * TALL : (n + 1) * TALL]).save(jpeg, "JPEG", quality=85, progressive=True)
        body = jpeg.getvalue()
        structure = bytes([1, 0, 9, 8]) + WIDE.to_bytes(2, "big") + TALL.to_bytes(2, "big") + b"\x02"
        name = NAME.format(n + 1).encode() + b"\0"
        note = bytes([4]) + (len(name) + 3).to_bytes(2, "big") + name
        place = (n + 1).to_bytes(2, "big") + (1).to_bytes(2, "big") + SEGMENTS.to_bytes(2, "big")
        segment = bytes([128, 0, 13, 0, 3, 8]) + place + b"\x00"
        more = structure + note + segment
        head = bytes([0, 0, 16, 0]) + (16 + len(more)).to_bytes(4, "big") + (len(body) * 8).to_bytes(8, "big")
        yield head + more + body


def packet(kind, flag, count, data):
    return b"".join(n.to_bytes(2, "big") for n in (kind, flag << 14 | count, len(data) - 1)) + data


def packets():
    count = 0
    for number, content in enumerate(files()):
        content = number.to_bytes(2, "big") + (len(content) * 8).to_bytes(8, "big") + content
        parts = [content[i : i + 8000] for i in range(0, len(content), 8000)]
        for i, part in enumerate(parts):
            flag = (1 if i == 0 else 0) | (2 if i == len(parts) - 1 else 0)
            yield packet(100, flag, count, part + crc(part).to_bytes(2, "big"))
            count = (count + 1) & 0x3FFF
    yield packet(2047, 3, 0, bytes(7000))


def frames():
    stream, starts = b"", []
    for one in packets():
        starts.append(len(stream))
        stream += one
    code = ReedSolomon()
    scramble, state = bytearray(), 0xFF
    for _ in range(1020):
        byte = 0
        for _ in range(8):
            byte = byte << 1 | state & 1
            state = state >> 1 | ((state ^ state >> 3 ^ state >> 5 ^ state >> 7) & 1) << 7
        scramble.append(byte)
    for n in range(len(stream) // 884):
        first = next((s - n * 884 for s in starts if s >= n * 884), 9999)
        head = (0x4000 | 3 << 6 | 1).to_bytes(2, "big") + n.to_bytes(3, "big") + b"\0"
        data = head + (first if first < 884 else 2047).to_bytes(2, "big") + stream[n * 884 : (n + 1) * 884]
        whole = bytearray(data) + bytearray(128)
        for i in range(4):
            whole[892 + i :: 4] = bytes(code.parity(data[i::4]))
        yield b"\x1a\xcf\xfc\x1d" + bytes(a ^ b for a, b in zip(whole, scramble))


def pulse(t, a=0.5):
    """Root raised cosine."""
    t = numpy.where(numpy.abs(t) < 1e-6, 1e-6, t)
    t = numpy.where(numpy.abs(numpy.abs(4 * a * t) - 1) < 1e-6, t + 1e-5, t)
    top = numpy.sin(numpy.pi * t * (1 - a)) + 4 * a * t * numpy.cos(numpy.pi * t * (1 + a))
    return top / (numpy.pi * t * (1 - (4 * a * t) ** 2))


def signal(rate):
    # Six seconds, because a receiver needs a while to start.
    idle = b"\x55" * 110_000
    bits = numpy.unpackbits(numpy.frombuffer(idle + b"".join(frames()) + idle, numpy.uint8))
    late = numpy.concatenate([numpy.zeros(6, numpy.uint8), bits])
    taps = [late[6 - i : len(late) - i] for i in range(7)]
    # Without the inversion CCSDS puts on the second, as SatDump expects of this satellite.
    one = taps[0] ^ taps[1] ^ taps[2] ^ taps[3] ^ taps[6]
    two = taps[0] ^ taps[2] ^ taps[3] ^ taps[5] ^ taps[6]
    symbols = numpy.stack([one, two], axis=1).ravel() * 2.0 - 1
    length = int(len(symbols) * rate / SYMBOLS)
    noise = numpy.random.default_rng(1)
    padded = numpy.concatenate([numpy.zeros(12), symbols, numpy.zeros(13)])
    for start in range(0, length, 1 << 20):
        n = numpy.arange(start, min(length, start + (1 << 20)))
        at = n * (SYMBOLS / rate)
        whole = at.astype(int)
        out = sum(padded[whole + k + 12] * pulse(at - whole - k) for k in range(-10, 11))
        # A kilohertz off, as cheap receivers are, and with some noise.
        wave = out * numpy.exp(2j * numpy.pi * 1000 * n / rate)
        spread = 0.35 * numpy.sqrt(rate / SYMBOLS / 2)
        yield 0.1 * (wave + spread * (noise.normal(size=len(n)) + 1j * noise.normal(size=len(n))))


for part in signal(int(sys.argv[1])):
    pairs = numpy.stack([part.real, part.imag], axis=1)
    if sys.argv[2] == "f32":
        sys.stdout.buffer.write(pairs.astype("<f4").tobytes())
    else:
        sys.stdout.buffer.write((pairs * 32767).clip(-32768, 32767).astype("<i2").tobytes())
