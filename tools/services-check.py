#!/usr/bin/env python3
"""Tests tools/services.sh with real services of your user, under a name, ports and a
folder of their own, with a recording (or noise) in place of the radio. Nothing
outside is touched, nothing is left behind, and nothing is started with the computer.

    tools/services-check.py [--recording 40m-7150kHz-500k.cs16] [--program cqusdr] [PART ...]

The parts: well, full, killed, order, hangs, silent. Together they take about ten minutes,
because the watchdog is as patient here as in real life.
"""
import argparse, array, http.client, json, os, pathlib, signal, socket, subprocess, sys, tempfile, threading, time

ROOT = pathlib.Path(__file__).resolve().parent.parent
NAME, WEB, DATA, CONTROL, SPEECH = "cqcheck", 18095, 18590, 18591, 18178
bad = []


def stand_in_radio(recording):
    """What soapy_connector does: samples as floats on one port, commands on the other."""
    def listen(port):
        s = socket.socket()
        s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        s.bind(("127.0.0.1", port))
        s.listen()
        return s

    def control(s):
        while True:
            one = s.accept()[0]
            threading.Thread(target=lambda: [None for _ in one.makefile()], daemon=True).start()

    threading.Thread(target=control, args=(listen(CONTROL),), daemon=True).start()
    data = listen(DATA)
    while True:
        client = data.accept()[0]
        try:
            with open(recording if recording != "none" else "/dev/zero", "rb") as file:
                begun, sent = time.monotonic(), 0
                while True:
                    ints = array.array("h", file.read(40_000))
                    if len(ints) < 20_000:
                        file.seek(0)
                        continue
                    client.sendall(array.array("f", (i / 32768 for i in ints)).tobytes())
                    sent += 10_000
                    time.sleep(max(0, begun + sent / 500_000 - time.monotonic()))
        except OSError:
            pass


def stand_in_speech():
    import http.server

    class Says(http.server.BaseHTTPRequestHandler):
        """Is there, and nothing more: it must not hand out files."""

        def do_GET(self):
            self.send_response(200)
            self.send_header("Content-Length", "0")
            self.end_headers()

    http.server.ThreadingHTTPServer(("127.0.0.1", SPEECH), Says).serve_forever()


def check(what, good, more=""):
    print(f"{'ok  ' if good else 'FAIL'} {time.monotonic() - BEGUN:5.0f} s  {what}{'' if good else f': {more}'}", flush=True)
    if not good:
        bad.append(what)


def show(part, what):
    return subprocess.run(["systemctl", "--user", "show", f"{NAME}-{part}.service", "--property", what, "--value"], capture_output=True, text=True).stdout.strip()


def pid(part):
    return int(show(part, "MainPID") or 0)


def health():
    connection = http.client.HTTPConnection("127.0.0.1", WEB, timeout=3)
    try:
        connection.request("GET", "/healthz")
        return json.loads(connection.getresponse().read())
    except (OSError, ValueError, http.client.HTTPException):
        return {}
    finally:
        connection.close()


def until(what, seconds):
    """How long it took, or None."""
    begun = time.monotonic()
    while time.monotonic() - begun < seconds:
        if what():
            return time.monotonic() - begun
        time.sleep(.5)
    return None


def works():
    return health().get("ok") is True


def ids():
    return {part: show(part, "InvocationID") for part in ("server", "radio", "speech")}


def changed(before):
    return sorted(part for part, one in ids().items() if one != before[part])


def ctl(*words):
    subprocess.run(["systemctl", "--user", *words], check=True)


def is_new(part, before):
    return lambda: show(part, "InvocationID") not in ("", before[part])


def well():
    before = ids()
    looks = lambda: int(show("watch", "ExecMainStartTimestampMonotonic") or 0)
    seen = set()
    until(lambda: seen.add(looks()) or len(seen) > 5, 200)
    check(f"after {len(seen) - 1} looks nothing that is well was started again", len(seen) > 4 and changed(before) == [], changed(before))


def full():
    """So many connections from one address that the server hangs up on any other."""
    until(lambda: time.monotonic() - BEGUN > 65, 70)
    before, begun, held, refused = ids(), time.monotonic(), [], 0
    while time.monotonic() - begun < 100:
        # The server ends each after ten seconds without a whole request.
        held = [s for s in held if not s.closed_by_server()]
        try:
            while len(held) < 60:
                held.append(Held())
        except OSError:
            pass  # it was started again after all
        refused += health() == {}
        time.sleep(.2)
    for s in held:
        s.close()
    check("a server that is full hangs up", refused > 100, refused)
    check("and isn't started again for it", changed(before) == [], changed(before))


class Held(socket.socket):
    def __init__(self):
        super().__init__()
        self.connect(("127.0.0.1", WEB))
        self.setblocking(False)

    def closed_by_server(self):
        try:
            self.recv(1)
        except BlockingIOError:
            return False
        except OSError:
            pass
        self.close()
        return True


def killed():
    before = ids()
    os.kill(pid("server"), signal.SIGKILL)
    took = until(lambda: is_new("server", before)() and works(), 30)
    check(f"a server that was killed is back after {took or 0:.0f} seconds", took is not None)
    os.kill(pid("radio"), signal.SIGKILL)
    took = until(lambda: is_new("radio", before)() and works(), 60)
    check(f"so is the radio program, after {took or 0:.0f}", took is not None)
    # The watchdog comes by meanwhile, and most of all while they are starting.
    now = ids()
    time.sleep(70)
    check("and it is left at that", changed(now) == [] and works(), changed(now))


def order():
    ctl("stop", *(f"{NAME}-{part}.service" for part in ("server", "radio", "speech")))
    ctl("start", f"{NAME}-server.service")
    check("without a radio program the server answers", until(health, 20) is not None and not works())
    time.sleep(75)
    check("the watchdog starts nothing that was stopped on purpose", show("radio", "ActiveState") == show("speech", "ActiveState") == "inactive", show("radio", "ActiveState"))
    before = show("server", "InvocationID")
    ctl("start", f"{NAME}-radio.service", f"{NAME}-speech.service")
    took = until(works, 70)
    check(f"once the radio is there it goes on by itself, after {took or 0:.0f} seconds", took is not None and show("server", "InvocationID") == before)


def hangs():
    """The server just after its start, so that this shows the patience as well."""
    before = ids()
    ctl("restart", f"{NAME}-server.service")
    until(works, 30)
    before["server"], begun = show("server", "InvocationID"), time.monotonic()
    os.kill(pid("server"), signal.SIGSTOP)
    until(lambda: time.monotonic() - begun > 55 or is_new("server", before)(), 60)
    check("one that hangs while it may still be starting is left alone", changed(before) == [], changed(before))
    took = until(lambda: is_new("server", before)() and works(), 150)
    check(f"then it is started again; it was gone for {time.monotonic() - begun:.0f} seconds", took is not None)
    check("and nothing else was", changed(before) == ["server"], changed(before))


def silent():
    until(lambda: works() and time.monotonic() - BEGUN > 95, 100)
    before, begun = ids(), time.monotonic()
    os.kill(pid("radio"), signal.SIGSTOP)
    os.kill(pid("speech"), signal.SIGSTOP)
    took = until(lambda: is_new("speech", before)(), 200)
    check(f"captions that hang are started again after {took or 0:.0f} seconds", took is not None)
    took = until(lambda: is_new("radio", before)() and works(), 200)
    check(f"so is a radio program that sends nothing; it was silent for {time.monotonic() - begun:.0f}", took is not None)
    check("the server went on all the time", changed(before) == ["radio", "speech"], changed(before))


def main():
    options = argparse.ArgumentParser()
    options.add_argument("--recording", default="none")
    options.add_argument("--program", default=str(ROOT / "target/release/cqusdr"))
    options.add_argument("parts", nargs="*")
    options = options.parse_args()
    parts = {"well": well, "full": full, "killed": killed, "order": order, "hangs": hangs, "silent": silent}
    recording = options.recording if options.recording == "none" else os.path.realpath(options.recording)
    services = [str(ROOT / "tools/services.sh")]
    # Below target, because a data folder in /tmp would be in memory.
    (ROOT / "target").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="services-", dir=ROOT / "target") as data:
        me = f"/usr/bin/python3 {ROOT}/tools/services-check.py"
        run = subprocess.run([*services, "try", "--name", NAME, "--program", options.program, "--data", data, "--listen", f"127.0.0.1:{WEB}", "--history-gb", "0.1", "--memory", "2G",
                              "--radio", f"127.0.0.1:{DATA}:{CONTROL}", "--radio-program", f"{me} stand-in-radio {recording}", "--speech-program", f"{me} stand-in-speech", "--speech", f"127.0.0.1:{SPEECH}"])
        if run.returncode:
            sys.exit("they could not be started")
        try:
            check("they start, and the radio plays", until(works, 30) is not None, health())
            for part in options.parts or parts:
                parts[part]()
        finally:
            subprocess.run([*services, "remove", "--name", NAME])
            said = subprocess.run(["journalctl", "--user", "--unit", f"{NAME}-watch.service", "--since", f"-{int(time.monotonic() - BEGUN)}s", "--output", "cat", "--identifier", "python3"], capture_output=True, text=True).stdout
            print("the watchdog said:", *said.splitlines(), sep="\n  ")
        left = subprocess.run(["systemctl", "--user", "list-units", "--all", "--plain", "--no-legend", f"{NAME}-*"], capture_output=True, text=True).stdout
        check("the way back leaves nothing", left == "", left)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    if sys.argv[1:2] == ["stand-in-radio"]:
        stand_in_radio(sys.argv[2])
    elif sys.argv[1:] == ["stand-in-speech"]:
        stand_in_speech()
    else:
        BEGUN = time.monotonic()
        main()
