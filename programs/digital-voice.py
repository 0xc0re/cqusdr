#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Digital voice as a program of its own: radio signal in, speech and talkers out.

    digital-voice.py dmr|dstar|ysf|nxdn|p25|m17|freedv|rade|tetra|drm|hd1|hd2|hd3|hd4
    digital-voice.py dab PROGRAM

Reads I/Q around the channel from standard input: 32-bit floats at 48 kHz, for
freedv and rade at 8 kHz, for tetra at 96 kHz, for dab at 2,048 kHz, and for hd1
to hd4 bytes at 1,488,375 Hz.
Writes blocks to standard output: a letter, the length as 16 bits little endian,
and that many bytes. "a" is sound, 16-bit samples at 8 kHz, 48 kHz for
drm and dab and 44.1 kHz for hd1 to hd4; "t" is JSON about
who is talking.

It uses digiham and csdr, which are under the GPL, and so is this file, unlike
the rest of cqusdr, which only runs it.
"""
import array, io, json, os, pickle, random, socket, struct, subprocess, sys, threading, time

from digiham.ambe import Modes
from digiham.modules import (DigitalVoiceFilter, DmrDecoder, DstarDecoder, FskDemodulator, GfskDemodulator, MbeSynthesizer,
                             NarrowRrcFilter, NxdnDecoder, P25Decoder, WideRrcFilter, YsfDecoder)
from pycsdr.modules import Agc, Buffer, Convert, DcBlock, FmDemod
from pycsdr.types import AgcProfile, Format

BLOCK = 960 * 8  # 20 ms
out_lock = threading.Lock()


def send(kind, data):
    for at in range(0, len(data), 60000):
        part = data[at:at + 60000]
        with out_lock:
            sys.stdout.buffer.write(kind + struct.pack("<H", len(part)) + part)
            sys.stdout.buffer.flush()


def tell(talker):
    def plain(v):
        return v if isinstance(v, (int, float, bool)) else {str(k): plain(x) for k, x in v.items()} if isinstance(v, dict) else str(v)

    keep = {str(k): plain(v) for k, v in talker.items() if v is not None}
    send(b"t", json.dumps(keep).encode())


def start_codec():
    """The voice codec runs beside us and is reached through a socket."""
    # The place the client looks at when it is told nothing.
    socket, conf = "/tmp/codecserver.sock", "/tmp/codec.conf"
    with open(conf, "w") as f:
        f.write("[server:unixdomainsockets]\n\n[device:softmbe]\ndriver=softmbe\n")
    subprocess.Popen(["codecserver", "-c", conf], stdin=subprocess.DEVNULL, stdout=sys.stderr)
    for _ in range(100):
        if os.path.exists(socket):
            return ""
        time.sleep(0.05)
    sys.exit("the voice codec did not start")


def chain(first, steps):
    """Connect the steps, each reading from the one before. Returns the last buffer and everything to keep alive."""
    kept, source = [first], first
    for step in steps:
        step.setReader(source.getReader())
        source = Buffer(step.getOutputFormat())
        step.setWriter(source)
        kept += [step, source]
    return source, kept


def copy_out(reader, use):
    while True:
        data = reader.read()
        if data is None:
            return
        use(bytes(data))


class Plain(pickle.Unpickler):
    """The decoder packs what it knows this way. Nothing but plain values may come out."""

    def find_class(self, module, name):
        raise pickle.UnpicklingError(f"{module}.{name} is no plain value")


MBE = {
    "dstar": (DstarDecoder, WideRrcFilter, lambda: FskDemodulator(samplesPerSymbol=10), Modes.DStarMode),
    "dmr": (DmrDecoder, WideRrcFilter, lambda: GfskDemodulator(samplesPerSymbol=10), Modes.DmrMode),
    "ysf": (YsfDecoder, WideRrcFilter, lambda: GfskDemodulator(samplesPerSymbol=10), Modes.YsfMode),
    "nxdn": (NxdnDecoder, NarrowRrcFilter, lambda: GfskDemodulator(samplesPerSymbol=20), Modes.NxdnMode),
    "p25": (P25Decoder, WideRrcFilter, lambda: GfskDemodulator(samplesPerSymbol=10), Modes.P25Mode),
}


def mono(data):
    both = array.array("h", data)
    return array.array("h", ((a + b) // 2 for a, b in zip(both[::2], both[1::2]))).tobytes()


def mixed(data):
    both = array.array("f", data)
    return array.array("h", (int(max(-1.0, min(1.0, (a + b) / 2)) * 32767) for a, b in zip(both[::2], both[1::2]))).tobytes()


def pieces(stream, size, use):
    """Hand on what a program writes, in whole samples."""
    held = b""
    while data := stream.read1(16384):
        held += data
        whole = len(held) // size * size
        if whole:
            use(held[:whole])
        held = held[whole:]


def hd_radio(program):
    """The program reads our input by itself; we only pass on its sound and what it says about it."""
    radio = subprocess.Popen(["nrsc5", "-r", "-", "-o", "-", "-t", "raw", str(program)], stdout=subprocess.PIPE, stderr=subprocess.PIPE)

    def talkers():
        now = {}
        for line in radio.stderr:
            words = line.decode("utf-8", "replace").strip()[9:]
            name, _, value = words.partition(": ")
            key = {"Station name": "station", "Title": "title", "Artist": "artist"}.get(name)
            if not key or not value.strip() or now.get(key) == value:
                continue
            now[key] = value
            # The title comes first and its artist right after.
            if key == "station" and "title" not in now or key == "artist":
                tell(now)

    threading.Thread(target=talkers, daemon=True).start()
    pieces(radio.stdout, 4, lambda d: send(b"a", mono(d)))
    os._exit(0)


def lines(stream):
    """JSON, one object to a line. Anything else is passed over."""
    while line := stream.readline(65536):
        try:
            said = json.loads(line)
        except ValueError:
            continue
        if isinstance(said, dict):
            yield said


def drm():
    about = "/tmp/drm.sock"
    receiver = subprocess.Popen(["dream", "-c", "6", "--sigsrate", "48000", "--audsrate", "48000", "-I", "-", "-O", "-", "--status-socket", about],
                                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=sys.stderr, env={**os.environ, "QT_QPA_PLATFORM": "offscreen"})

    def talkers():
        while not os.path.exists(about):
            time.sleep(0.2)
        status = socket.socket(socket.AF_UNIX)
        status.connect(about)
        for said in lines(status.makefile("rb")):
            services = said.get("service_list")
            names = [s.get("label") for s in services if isinstance(s, dict) and s.get("is_audio")] if isinstance(services, list) else []
            if names and names[0]:
                tell({"station": names[0]})

    threading.Thread(target=talkers, daemon=True).start()
    threading.Thread(target=pieces, args=(receiver.stdout, 4, lambda d: any(d) and send(b"a", mono(d))), daemon=True).start()
    level = 0.0
    while data := sys.stdin.buffer.read(BLOCK):
        x = array.array("f", data[:len(data) // 4 * 4])
        level = max(level * 0.98, max(map(abs, x), default=0), 1e-9)
        receiver.stdin.write(array.array("h", (int(v / level * 16000) for v in x)).tobytes())
        receiver.stdin.flush()
    os._exit(0)


def tetra():
    """The program names no callers in a way that can be trusted, only their network."""
    about = "/tmp/tetra.json"
    os.mkfifo(about)
    receiver = subprocess.Popen(["tetrarx", "-i", "/dev/stdin", "-f", "f32", "-r", "96000", "-d", "18000,20000", "-t", "0,5000",
                                 "-w", "/dev/stdout", "-c", "1", "-j", about], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)

    def talkers():
        network, told = None, 0.0
        for said in lines(open(about, "rb")):
            country, _, rest = str(said.get("CC", "")).partition(",")
            if country.isdecimal() and rest.partition(",")[0].isdecimal():
                network = f"Network {country}-{rest.partition(',')[0]}"
            if network and said.get("VOICE") == 1 and time.monotonic() - told > 1:
                told = time.monotonic()
                tell({"source": network, "encryption": "encrypted" if said.get("ENC") == 1 else None})

    threading.Thread(target=talkers, daemon=True).start()
    receiver.stdout.read(44)  # the head of a WAV file
    pieces(receiver.stdout, 2, lambda d: any(d) and send(b"a", d))
    os._exit(0)


def freedv(command):
    """One side of the signal is what an amateur's receiver would play to the modem."""
    modem = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=sys.stderr)
    threading.Thread(target=pieces, args=(modem.stdout, 2, lambda d: any(d) and send(b"a", d)), daemon=True).start()
    level = 0.0
    while data := sys.stdin.buffer.read(160 * 8):
        x = array.array("f", data[:len(data) // 8 * 8])[::2]
        level = max(level * 0.98, max(map(abs, x), default=0), 1e-9)
        modem.stdin.write(array.array("h", (int(v / level * 12000) for v in x)).tobytes())
        modem.stdin.flush()
    os._exit(0)


def dab(wanted):
    """One block holds many programs; `wanted` counts through them."""
    from csdreti.modules import EtiDecoder
    from pycsdr.modules import Shift

    rate, most_hz = 2048000, 1000
    # The decoder takes big pieces at once.
    signal, straight = Buffer(Format.COMPLEX_FLOAT, size=2097152), Buffer(Format.COMPLEX_FLOAT, size=2097152)
    shift, decoder, frames, about = Shift(0), EtiDecoder(), Buffer(Format.CHAR), Buffer(Format.CHAR)
    shift.setReader(signal.getReader())
    shift.setWriter(straight)
    decoder.setMetaWriter(about)
    decoder.setReader(straight.getReader())
    decoder.setWriter(frames)
    # Read from the start, so that nothing waits for the choice below.
    held = frames.getReader()

    def play(service, name):
        decoder.setServiceIdFilter([service])
        player = subprocess.Popen(["dablin", "-p", "-s", f"{service:#06x}"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)

        def feed(data):
            player.stdin.write(data)
            player.stdin.flush()

        def sound():
            # It says how it will write before it does. All but the oldest stations send this.
            for line in player.stderr:
                if b"format set" in line:
                    if b"samplerate: 48000, channels: 2, output: 32bit float" not in line:
                        sys.exit("this program has a kind of sound we can't play")
                    break
            threading.Thread(target=lambda: [None for _ in player.stderr], daemon=True).start()
            tell({"station": name})
            pieces(player.stdout, 8, lambda d: send(b"a", mixed(d)))
            os._exit(0)

        threading.Thread(target=copy_out, args=(held, feed), daemon=True).start()
        threading.Thread(target=sound, daemon=True).start()

    def follow():
        off_hz, programs, changed, playing = 0.0, {}, 0.0, False
        reader = about.getReader()
        while (data := reader.read()) is not None:
            stream = io.BytesIO(bytes(data))
            while True:
                try:
                    said = Plain(stream).load()
                except (EOFError, pickle.UnpicklingError):
                    break
                if not isinstance(said, dict):
                    continue
                coarse, fine = said.get("coarse_frequency_shift"), said.get("fine_frequency_shift")
                if coarse:
                    # Only the direction is known; uneven steps keep it from going back and forth.
                    off_hz += (-32 if coarse > 0 else 32) * random.random()
                elif fine and abs(fine) > 10:
                    off_hz -= fine / 3
                off_hz = max(-most_hz, min(most_hz, off_hz))
                shift.setRate(off_hz / rate)
                found = said.get("programmes")
                if isinstance(found, dict) and found != programs:
                    programs, changed = found, time.monotonic()
                # The list comes in parts. Wait for all of it, so that a place keeps its program.
                if not playing and programs and time.monotonic() - changed > 2:
                    playing = True
                    names = sorted(programs.items())
                    at = wanted % len(names)
                    play(names[at][0], f"{names[at][1].strip()} ({at + 1} of {len(names)})")

    threading.Thread(target=follow, daemon=True).start()
    while data := sys.stdin.buffer.read(rate // 50 * 8):
        signal.write(data)
    time.sleep(1)
    os._exit(0)


def main():
    mode = sys.argv[1]
    if mode == "dab":
        return dab(int(sys.argv[2]))
    if mode in ("hd1", "hd2", "hd3", "hd4"):
        return hd_radio(int(mode[2]) - 1)
    if mode == "drm":
        return drm()
    if mode == "freedv":
        # Without a squelch it plays the bare noise while nobody talks.
        return freedv(["freedv_rx", "--squelch", "-2", "700D", "-", "-"])
    if mode == "rade":
        # Our own build where there is one: the image's needs a newer processor than many have.
        return freedv(["/rade-speech"] if os.path.exists("/rade-speech") else ["webrx_rade_decode", "-v", "0"])
    if mode == "tetra":
        return tetra()
    signal = Buffer(Format.COMPLEX_FLOAT)
    if mode in MBE:
        make, shape, slicer, codec = MBE[mode]
        decoder, about = make(), Buffer(Format.CHAR)
        decoder.setMetaWriter(about)
        agc = Agc(Format.SHORT)
        agc.setProfile(AgcProfile.SLOW)
        agc.setMaxGain(3)
        speech, kept = chain(signal, [FmDemod(), DcBlock(), shape(), slicer(), decoder, MbeSynthesizer(codec, start_codec()), DigitalVoiceFilter(), agc])

        def talkers():
            held, reader = b"", about.getReader()
            while (data := reader.read()) is not None:
                held += bytes(data)
                while held:
                    stream = io.BytesIO(held)
                    try:
                        talker = Plain(stream).load()
                    except (EOFError, pickle.UnpicklingError) as e:
                        if isinstance(e, pickle.UnpicklingError) and "truncated" not in str(e):
                            held = b""
                        break
                    held = held[stream.tell():]
                    if isinstance(talker, dict):
                        tell(talker)

        threading.Thread(target=talkers, daemon=True).start()
        threading.Thread(target=copy_out, args=(speech.getReader(), lambda d: send(b"a", d)), daemon=True).start()
    elif mode == "m17":
        program = subprocess.Popen(["m17-demod", "-l"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        swing, kept = chain(signal, [FmDemod(), Convert(Format.FLOAT, Format.SHORT)])

        def feed(data):
            program.stdin.write(data)
            program.stdin.flush()

        def speech():
            while data := program.stdout.read1(4096):
                send(b"a", data)

        def talkers():
            for line in program.stderr:
                words = line.decode("utf-8", "replace").strip()
                if words.startswith("SRC:"):
                    parts = dict(p.split(":", 1) for p in words.split(", ") if ":" in p)
                    tell({"protocol": "M17", "source": parts.get("SRC", "").strip(), "destination": parts.get("DEST", "").strip()})

        for job, args in ((copy_out, (swing.getReader(), feed)), (speech, ()), (talkers, ())):
            threading.Thread(target=job, args=args, daemon=True).start()
    else:
        sys.exit(f"there is no {mode}")
    while data := sys.stdin.buffer.read(BLOCK):
        signal.write(data)
    time.sleep(1)
    os._exit(0)


main()
