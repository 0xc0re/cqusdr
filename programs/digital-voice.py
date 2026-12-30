#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Digital voice as a program of its own: radio signal in, speech and talkers out.

    digital-voice.py dmr|dstar|ysf|nxdn|p25|m17|freedv|rade|nora|nora1|mondrian|tetra|drm|hd1|hd2|hd3|hd4
    digital-voice.py dab PROGRAM
    digital-voice.py modes

The last prints which of these can be heard here. The others read I/Q around the channel from standard input: 32-bit floats at 48 kHz, for
freedv, rade, nora (its second version), nora1 and mondrian at 8 kHz, for tetra at 96 kHz, for dab at 2,048 kHz, and for hd1
to hd4 bytes at 1,488,375 Hz.
Writes blocks to standard output: a letter, the length as 16 bits little endian,
and that many bytes. "a" is sound, 16-bit samples at 8 kHz, 16 kHz for rade, both noras and mondrian, 48 kHz for
drm and dab and 44.1 kHz for hd1 to hd4; "t" is JSON about
who is talking, and "s" JSON about how strong a signal is that is being followed and whom
it is from, once a second, from nora, nora1 and mondrian.

It uses digiham and csdr, which are under the GPL, and so is this file, unlike
the rest of cqusdr, which only runs it.
"""
import array, io, json, os, pickle, shutil, socket, struct, subprocess, sys, tempfile, threading, time

from digiham.ambe import Modes
from digiham.modules import (DigitalVoiceFilter, DmrDecoder, DstarDecoder, FskDemodulator, GfskDemodulator, MbeSynthesizer,
                             NarrowRrcFilter, NxdnDecoder, P25Decoder, WideRrcFilter, YsfDecoder)
from pycsdr.modules import Agc, Buffer, Convert, DcBlock, FmDemod
from pycsdr.types import AgcProfile, Format

BLOCK = 960 * 8  # 20 ms
FOLDER = tempfile.gettempdir()  # ours alone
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
    """The voice codec runs beside us. Returns where it listens."""
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        place = s.getsockname()
    conf = os.path.join(FOLDER, "codec.conf")
    with open(conf, "w") as f:
        f.write(f"[server:tcp]\nbind=127.0.0.1\nport={place[1]}\n\n[device:softmbe]\ndriver=softmbe\n")
    codec = subprocess.Popen(["codecserver", "-c", conf], stdin=subprocess.DEVNULL, stdout=sys.stderr)
    for _ in range(100):
        try:
            socket.create_connection(place, 1).close()
            return f"{place[0]}:{place[1]}"
        except OSError:
            time.sleep(0.05)
        if codec.poll() is not None:
            break
    sys.exit("the voice codec did not start")
# Each has its network in a file beside it.
WEIGHED = "nora", "nora1", "mondrian"


def modes():
    """What can be heard with the programs that are here."""
    needs = {"m17": "m17-demod", "freedv": "freedv_rx", "rade": "rade-speech", **{mode: f"{mode}-speech" for mode in WEIGHED}, "tetra": "tetrarx", "drm": "dream", "dab": "dablin",
             **dict.fromkeys(("hd1", "hd2", "hd3", "hd4"), "nrsc5")}
    works = [mode for mode, program in needs.items() if shutil.which(program)]
    try:
        # Without the codec itself, its server starts all the same.
        MbeSynthesizer(Modes.DmrMode, start_codec())
        works += MBE
    except (Exception, SystemExit) as e:
        print(f"no voice codec: {e}", file=sys.stderr)
    print(*works, flush=True)
    os._exit(0)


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
    about = os.path.join(FOLDER, "drm.json")
    receiver = subprocess.Popen(["dream", "-c", "6", "--sigsrate", "48000", "--audsrate", "48000", "-I", "-", "-O", "-", "--status-file", about],
                                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=sys.stderr, env={**os.environ, "QT_QPA_PLATFORM": "offscreen"})

    def talkers():
        while True:
            time.sleep(1)
            try:
                with open(about) as f:
                    services = json.load(f).get("services")
            except (OSError, ValueError, AttributeError):
                continue
            names = [s.get("label") for s in services if isinstance(s, dict) and s.get("audio")] if isinstance(services, list) else []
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
    about = os.path.join(FOLDER, "tetra.json")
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


def modem(*command):
    """Our own programs write the blocks themselves. They get both parts of the signal, as that for RADE finds mirrored ones too."""
    modem = subprocess.Popen(command, stdin=subprocess.PIPE, stderr=subprocess.DEVNULL)
    level = 0.0
    while data := sys.stdin.buffer.read(160 * 8):
        x = array.array("f", data[:len(data) // 8 * 8])
        level = max(level * 0.98, max(map(abs, x), default=0), 1e-9)
        modem.stdin.write(array.array("h", (int(v / level * 12000) for v in x)).tobytes())
        modem.stdin.flush()
    os._exit(0)


class DabTuning:
    """How far to shift the signal so that the decoder finds its carriers where it expects them.

    The decoder measures the distance to the nearest carrier well, but not always which carrier
    that is: one off, it reads nothing and says nothing about it, and on noise or after lost
    signal it names any. So settle on the nearest one, and if nothing is read there, try the next.
    """

    CARRIER_HZ, REACH_HZ = 1000, 1500
    # All counted in reports, about ten a second.
    TRY, TRY_AT_MOST = 6, 40
    LOCK = 10  # the decoder wants this many good ones in a row before it lets frames out
    GIVE_UP = 100

    def __init__(self):
        self.off_hz = 0.0
        self.home_hz = None  # where frames came out
        self.flowing = False  # set whenever one does
        self.quiet = 0  # reports since the last
        self.patience, self.settled, self.stayed = self.TRY, 0, 0
        self.last_coarse = None

    def read(self):
        """Some text was read. Give it time to lock."""
        self.settled = min(self.settled, self.patience - 3 * self.LOCK)

    def report(self, coarse, fine_hz):
        """What the decoder measured last. Returns the new shift."""
        if self.flowing:
            self.flowing, self.quiet = False, 0
            if self.home_hz is None and 0 < self.stayed < self.LOCK:
                # Too soon for this carrier. The signal waited in a buffer since the one before.
                self.off_hz = self.within(self.off_hz - self.CARRIER_HZ)
            self.home_hz = self.off_hz
        self.quiet += 1
        self.stayed += 1
        if fine_hz and abs(fine_hz) > 10:
            self.off_hz -= fine_hz / 3
        if self.home_hz is not None:
            # The right one is known, so nothing but its drift is followed.
            self.off_hz = max(self.home_hz - 400, min(self.home_hz + 400, self.off_hz))
            if self.quiet > self.GIVE_UP:
                self.home_hz, self.patience, self.settled = None, self.TRY_AT_MOST, 0
            return self.off_hz
        # Noise is never settled for long, and names no carrier twice in a row for long.
        steady = coarse == self.last_coarse if coarse else abs(fine_hz or 0) < 60
        self.last_coarse = coarse
        self.settled = self.settled + 1 if steady else min(self.settled, 0)
        if self.settled >= self.patience:
            self.off_hz += self.CARRIER_HZ
            # Slower every time, in case the signal comes late or is weak.
            self.patience, self.settled, self.stayed = min(self.patience + 2, self.TRY_AT_MOST), 0, 0
        self.off_hz = self.within(self.off_hz)
        return self.off_hz

    def within(self, hz):
        return (hz + self.REACH_HZ) % (2 * self.REACH_HZ) - self.REACH_HZ


def dab(wanted):
    """One block holds many programs; `wanted` counts through them."""
    from csdreti.modules import EtiDecoder
    from pycsdr.modules import Shift

    rate, frame = 2048000, 196608
    # Three seconds, more than the server sends at once after a wait. When a buffer is overrun all
    # of it is lost, and whole frames leave the decoder in step.
    signal, straight = Buffer(Format.COMPLEX_FLOAT, size=frame * 32), Buffer(Format.COMPLEX_FLOAT, size=frame * 32)
    shift, decoder, about = Shift(0), EtiDecoder(), Buffer(Format.CHAR)
    frames = Buffer(Format.CHAR, size=6144 * 64)  # whole ones here too
    shift.setReader(signal.getReader())
    shift.setWriter(straight)
    decoder.setMetaWriter(about)
    decoder.setReader(straight.getReader())
    decoder.setWriter(frames)
    held = frames.getReader()
    tuning, players = DabTuning(), []

    def pass_on(data):
        tuning.flowing = True
        for player in players[:]:
            try:
                player.stdin.write(data)
                player.stdin.flush()
            except OSError:
                pass  # it ended, and whoever hears it sees to that

    def play(service, name):
        decoder.setServiceIdFilter([service])
        player = subprocess.Popen(["dablin", "-p", "-s", f"{service:#06x}"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        players.append(player)

        def sound():
            # It says how it will write before it does.
            channels = 2
            for line in player.stderr:
                if b"format set" in line:
                    if b"samplerate: 48000, channels: " not in line:
                        # Left alone, it would soon hold up everything before it.
                        players.remove(player)
                        player.kill()
                        sys.exit("this program has a kind of sound we can't play")
                    channels = 1 if b"channels: 1" in line else 2
                    break
            threading.Thread(target=lambda: [None for _ in player.stderr], daemon=True).start()
            tell({"station": name})
            pieces(player.stdout, 2 * channels, lambda d: send(b"a", mono(d) if channels == 2 else d))
            os._exit(0)

        threading.Thread(target=sound, daemon=True).start()

    def follow():
        programs, changed, playing = {}, 0.0, False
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
                if "coarse_frequency_shift" in said or "fine_frequency_shift" in said:
                    shift.setRate(tuning.report(said.get("coarse_frequency_shift"), said.get("fine_frequency_shift")) / rate)
                else:
                    tuning.read()
                found = said.get("programmes")
                if isinstance(found, dict) and found != programs:
                    programs, changed = found, time.monotonic()
                # The list comes in parts. Wait for all of it, so that a place keeps its program.
                if not playing and programs and time.monotonic() - changed > 2:
                    playing = True
                    names = sorted(programs.items())
                    at = wanted % len(names)
                    play(names[at][0], f"{names[at][1].strip()} ({at + 1} of {len(names)})")

    threading.Thread(target=copy_out, args=(held, pass_on), daemon=True).start()
    threading.Thread(target=follow, daemon=True).start()
    while data := sys.stdin.buffer.read(rate // 50 * 8):
        signal.write(data)
    time.sleep(1)
    os._exit(0)


def main():
    mode = sys.argv[1]
    if mode == "modes":
        return modes()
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
        return modem("rade-speech")
    if mode in WEIGHED:
        program = shutil.which(f"{mode}-speech")
        return modem(program, os.path.join(os.path.dirname(program), f"../lib/{mode}.bin"))
    if mode == "tetra":
        return tetra()
    signal = Buffer(Format.COMPLEX_FLOAT)
    if mode in MBE:
        make, shape, slicer, codec = MBE[mode]
        decoder, about = make(), Buffer(Format.CHAR)
        decoder.setMetaWriter(about)
        agc = Agc(Format.SHORT)
        agc.setProfile(AgcProfile.SLOW)
        agc.setMaxGain(20)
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
            os._exit(1)  # it ended, and the server starts us again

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
