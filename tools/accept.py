"""The acceptance checks behind tools/accept.sh. Prints numbers, never what was said or decoded."""
import array, collections, json, math, os, pathlib, re, shutil, socket, subprocess, sys, tempfile, time, urllib.request, wave

ROOT = pathlib.Path(__file__).resolve().parent.parent
RECORDINGS = pathlib.Path(os.environ["CQ_RECORDINGS"])
BIN = ROOT / "target/release"
MODEL = ROOT / "data/models/ggml-small.en-q5_1.bin"
WHISPER = "ghcr.io/ggml-org/whisper.cpp:main"
# Any image with WSJT-X's jt9 in it. Only the image is used, never a running receiver.
WSJTX = os.environ.get("CQ_WSJTX_IMAGE", "slechev/openwebrxplus-softmbe@sha256:5350218b9d943d159236efa8d896f4efe6dcc178c4dcb7063ace9694a4c76892")
PORT = int(os.environ.get("CQ_PORT", 8195))  # not that of a station; another one for each run at the same time
SHOTS = pathlib.Path(os.environ.get("CQ_SHOTS", tempfile.gettempdir() + "/cqusdr-shots"))
results = []


def report(name, passed, numbers):
    results.append(passed)
    print(f"{'PASS' if passed else 'FAIL'}  {name}: {numbers}", flush=True)


def expected(name):
    return json.loads((RECORDINGS / f"expected/{name}.json").read_text())


def rate(name):
    """Samples per second, from the end of a name like 80m-3750kHz-500k.cs16."""
    return int(re.search(r"(\d+)k\.cs16$", name)[1]) * 1000


def health():
    return json.load(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/healthz", timeout=5))


class Server:
    """The real server playing a recording, with settings of its own in the work folder."""

    def __init__(self, work, recording, usual_limits=False, more=""):
        data = work / "data"
        data.mkdir(exist_ok=True)
        text = (ROOT / "crates/server/src/default-config.toml").read_text()
        # Most checks run every listener from the same address.
        for name in () if usual_limits else ("listeners_per_address", "receivers_per_address", "receivers_total", "playheads_per_address"):
            text = re.sub(rf"^{name} = .*", f"{name} = 400", text, flags=re.M)
        text = text.replace('# speech = "127.0.0.1:8178"', 'speech = "127.0.0.1:8178"')
        (data / "config.toml").write_text(text + more)
        themes = ROOT / "docs/mockup/themes"
        if themes.is_dir():
            shutil.copytree(themes, data / "themes", dirs_exist_ok=True)
        self.log = open(work / "server.log", "a")
        command = [BIN / "cqusdr", "--file", RECORDINGS / recording, "--listen", f"127.0.0.1:{PORT}", "--data", data]
        environment = {**os.environ, "PATH": f"{work / 'bin'}:{os.environ['PATH']}"}
        with socket.socket() as probe:  # or a server that is there already would be judged instead
            if not probe.connect_ex(("127.0.0.1", PORT)):
                sys.exit(f"something is running on port {PORT} already; choose another with CQ_PORT")
        self.process = subprocess.Popen(command, stderr=self.log, stdout=self.log, env=environment)

    def __enter__(self):
        for _ in range(100):
            if self.process.poll() is not None:
                sys.exit(f"the server ended at once; is port {PORT} taken?")
            try:
                health()
                return self
            except OSError:
                time.sleep(0.05)
        sys.exit("the server does not answer")

    def __exit__(self, *_):
        self.process.terminate()
        self.process.wait(10)

    def cpu_seconds(self):
        fields = pathlib.Path(f"/proc/{self.process.pid}/stat").read_text().rsplit(")", 1)[1].split()
        return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")


def client(out, freq, mode, seconds, *more):
    command = [BIN / "examples/client", "--url", f"ws://127.0.0.1:{PORT}/ws", "--freq", freq, "--mode", mode, "--seconds", seconds, "--out", out, *more]
    return subprocess.Popen([str(c) for c in command], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)


def finish(process):
    """What the client printed, when its first sample was sent, and how many samples it missed."""
    text, _ = process.communicate(timeout=300)
    if process.returncode:
        sys.exit(f"the client failed: {text.strip().splitlines()[-1]}")
    return text, int(re.search(r"first sample at (\d+)", text)[1]), int(re.search(r"(\d+) of them silence", text)[1])


def plain(words):
    return " ".join(re.sub(r"[^a-z0-9 ]", " ", words.lower().replace("'", "")).split())


def speech(work, name, least):
    want = expected(name)
    seconds = want.get("speech_to_s") or (RECORDINGS / want["file"]).stat().st_size / 4 / rate(want["file"])
    with Server(work, want["file"]):
        time.sleep(1)
        # From the very beginning, through the time machine.
        _, _, missed = finish(client(work / "speech.wav", want["freq_hz"], want["mode"], seconds, "--ago", 3600))
    run = subprocess.run(
        ["docker", "run", "--rm", "--pull", "never", "--network", "none", "-v", f"{work}:/in:ro", "-v", f"{MODEL.parent}:/models:ro",
         "--entrypoint", "/app/build/bin/whisper-cli", WHISPER, "-m", f"/models/{MODEL.name}", "-f", "/in/speech.wav", "-nt", "-t", "8"],
        capture_output=True, text=True)
    if run.returncode:
        sys.exit("whisper failed: " + run.stderr.strip()[-300:])
    heard = plain(run.stdout)
    matched = [p for p in want["must_contain"] if plain(p) in heard]
    report(name, len(matched) >= least and not missed,
           f"{len(matched)} of {len(want['must_contain'])} phrases (at least {least}): {matched}; {missed} samples lost")


def captions(work):
    """As a visitor: the words of a net and of the weather, and none of a private conversation."""
    found = {}
    for name, more in ("net", '\n[[nets]]\nname = "Net"\nfreq_hz = 3909000.0\n'), ("weather", ""):
        want = expected(name)
        (work / "data").mkdir(exist_ok=True)
        (work / "data" / "station.toml").write_text("keep_captions = true\n")
        with Server(work, want["file"], more=more):
            time.sleep(1)
            # Amateurs are kept to the owner here, which is a setting. Someone else's conversation, and the net's frequency with the filter pushed over to a neighbor.
            others = [
                client(work / f"private{n}.wav", freq, "lsb", 30, "--ago", 3600, "--decoder", "captions", "--passband", band)
                for n, (freq, band) in enumerate([(3860500, "-2800:-100"), (3909000, "-5900:-3000"), (3909000, "0:2900")])
            ] if name == "net" else []
            heard = finish(client(work / "said.wav", want["freq_hz"], want["mode"], 34 if others else 18, "--ago", 3600, "--decoder", "captions"))[0]
            private = "".join(finish(other)[0] for other in others)
        said = plain(heard)
        found[name] = sum(plain(p) in said for p in want["must_contain"])
        leaked = [line for line in private.splitlines() if line and not re.match(r"(first sample|wrote|server:) ", line)]
        found["private lines"] = found.get("private lines", 0) + len(leaked)
    report("captions", found["net"] >= 3 and found["weather"] >= 2 and not found["private lines"],
           f"{found['net']} of 5 phrases of the net (at least 3), {found['weather']} of 3 of the weather (at least 2), {found['private lines']} lines from three private receivers (none allowed)")


def ft8(work):
    script = f'#!/bin/sh\nexec docker run --rm --pull never --network none -u $(id -u):$(id -g) -v "$PWD:$PWD" -w "$PWD" --entrypoint /usr/bin/timeout {WSJTX} 100 jt9 "$@"\n'
    (work / "bin").mkdir(exist_ok=True)
    (work / "bin/jt9").write_text(script)
    (work / "bin/jt9").chmod(0o755)
    known = found = extra = 0
    for name, band in expected("ft8").items():
        length = (RECORDINGS / name).stat().st_size / 4 / rate(name)
        # FT8 is sent on the quarter minute, so play the recording in step with the clock.
        phase = -band["slots"][0]["starts_at_s"] % 15
        time.sleep((phase - time.time() - 0.05) % 15)
        with Server(work, name):
            time.sleep(1)
            text, start, _ = finish(client(work / "ft8.wav", band["dial_hz"], "usb", length + 14, "--ago", 3600, "--decoder", "ft8", "--passband", "100:3000"))
        decoded = [(int(ms) / 1000 - start / 1000, message.strip()) for ms, message in re.findall(r"^(\d{13}) (.*)$", text, re.M)]
        for slot in band["slots"]:
            begin = slot["starts_at_s"]
            heard = collections.Counter(m for at, m in decoded if begin - 3 <= at < begin + 12)
            want = collections.Counter(m["text"].strip() for m in slot["messages"])
            known += want.total()
            found += (want & heard).total()
            extra += (heard - want).total()
    report("ft8", found >= 95, f"{found} of {known} known messages (at least 95), {extra} others")


def samples(path):
    with wave.open(str(path)) as w:
        return array.array("h", w.readframes(w.getnframes()))


def correlation(a, b):
    ma, mb = sum(a) / len(a), sum(b) / len(b)
    ab = sum((x - ma) * (y - mb) for x, y in zip(a, b))
    return ab / math.sqrt(sum((x - ma) ** 2 for x in a) * sum((y - mb) ** 2 for y in b) or 1)


def time_machine(work):
    net = expected("net")
    with Server(work, net["file"]):
        time.sleep(1)
        live = client(work / "live.wav", net["freq_hz"], net["mode"], 40)
        other = client(work / "other.wav", net["freq_hz"] - 20_000, net["mode"], 40)
        time.sleep(26)
        _, then, lost_then = finish(client(work / "then.wav", net["freq_hz"], net["mode"], 10, "--ago", 20))
        now = time.time() * 1000
        _, start, lost_live = finish(live)
        _, _, lost_other = finish(other)
    first, again = samples(work / "live.wav"), samples(work / "then.wav")
    # Times are whole milliseconds, so look for the exact fit close by. Skip the first second, while the level settles.
    offset, piece = round((then - start) * 12), again[12_000:]
    fits = {d: correlation(first[offset + d + 12_000:][: len(piece)], piece) for d in range(-24, 25)}
    best = max(fits, key=fits.get)
    report("time", fits[best] > 0.95 and not (lost_live or lost_other or lost_then),
           f"correlation {fits[best]:.4f} (above 0.95), {best / 12:+.1f} ms apart, started {(now - then) / 1000 - 10:.1f} s back; "
           f"samples lost by the two live listeners: {lost_live} and {lost_other}")


def slow(work):
    """Lines that can't carry everything, and a fast one to somebody far away. Before anything was done
    about it, sound and waterfall came 27 seconds late on the first of them, and 31 on the second."""
    from slow_line import Line, listen, words, worst
    cases = [("500 kbit/s", 500, 50, 16, 1.0), ("300 kbit/s", 300, 50, 16, 2.0), ("500 kbit/s behind a large buffer", 500, 50, 256, 1.0),
             ("20 Mbit/s, 150 ms away", 20_000, 150, 16, 1.0), ("a good line", 100_000, 5, 16, 0.5)]
    # Lines too narrow even for the sound: (name, kbit, receivers, the longest time without a row, the most sound missing in 30 s).
    # The page calls the radio silent after five seconds without a row.
    narrow = [("four receivers at 200 kbit/s", 200, 4, 2.9, 60), ("100 kbit/s", 100, 1, 2.9, 3)]
    with Server(work, "80m-3750kHz-500k.cs16"):
        time.sleep(45)  # enough of the past for the picture to be filled in, which must not hold up the sound
        for name, kbit, delay, held, latest in cases:
            line = Line(PORT, kbit, delay, held)
            out = listen(line.at, 40)
            line.close()
            gone, rows = sum(s for _, s in out["missing"]), sum(at > 10 for at, _ in out["rows"]) / 30
            good = worst(out["sound"])[1] < latest and gone < 0.5 and (kbit < 1000 or not gone and rows > 19.5)
            report(f"slow, {name}", good, words(out, 40))
        for name, kbit, receivers, longest, most in narrow:
            line = Line(PORT, kbit, 50)
            out = listen(line.at, 40, receivers)
            line.close()
            came = [10, *(at for at, _ in out["rows"] if at > 10), 40]
            gap, gone = max(b - a for a, b in zip(came, came[1:])), sum(s for at, s in out["missing"] if at > 10)
            report(f"slow, {name}", gap < longest and gone < most, f"{gap:.2f} s at most without a row; {words(out, 40)}")


def load(work):
    with Server(work, "80m-3750kHz-500k.cs16", usual_limits=True) as server:
        time.sleep(1)
        before, started = server.cpu_seconds(), time.time()
        run = subprocess.run([BIN / "examples/load", "--url", f"ws://127.0.0.1:{PORT}/ws", "--seconds", "60"], capture_output=True, text=True)
        cores = (server.cpu_seconds() - before) / (time.time() - started)
        skipped = health()["radio"]["skipped_samples"]
    words = (run.stdout + run.stderr).strip().replace("\n", "; ")
    report("load", run.returncode == 0 and not skipped, f"{words}; server used {cores:.2f} of a core, skipped {skipped} radio samples")


def browser(work):
    from accept_browser import check
    with Server(work, "80m-3750kHz-500k.cs16"):
        SHOTS.mkdir(parents=True, exist_ok=True)
        time.sleep(75)  # enough of the past to fill the picture and to go back into
        good, bad = check(f"http://127.0.0.1:{PORT}/", expected("net")["freq_hz"], SHOTS)
    report("browser", good and not bad, f"{len(good)} of {len(good) + len(bad)} steps; screenshots in {SHOTS}" + "".join(f"\n        failed: {b}" for b in bad))


CHECKS = {
    "net": lambda work: speech(work, "net", 4), "weather": lambda work: speech(work, "weather", 2),
    "captions": captions, "ft8": ft8, "time": time_machine, "slow": slow, "load": load, "browser": browser,
}
wanted = sys.argv[1:] or list(CHECKS)
if unknown := set(wanted) - set(CHECKS):
    sys.exit(f"no such check: {', '.join(unknown)}")
# Only we may read it, and it is gone afterwards: it holds sound and decoded text.
with tempfile.TemporaryDirectory(prefix="cqusdr-accept-") as folder:
    for name in wanted:
        CHECKS[name](pathlib.Path(folder))
print(f"{sum(results)} of {len(results)} checks passed")
sys.exit(not all(results))
