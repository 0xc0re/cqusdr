#!/usr/bin/env python3
"""Attacks a server of its own, on this machine only, the way strangers on the
internet would, while an ordinary listener listens. Fails if the listener
notices, the server grows without end, or anything opens that should not.

    tools/attack.py [RECORDING.cs16]

Takes about two minutes. Needs the release build. Without a recording it makes noise.
"""
import array, base64, json, os, pathlib, random, re, resource, socket, struct, subprocess, sys, tempfile, threading, time

ROOT = pathlib.Path(__file__).resolve().parent.parent
PORT = int(os.environ.get("CQ_PORT", 8123))
random.seed(1)
failures = []


def check(name, good, detail=""):
    print(f"{'ok  ' if good else 'FAIL'} {name}{f'  ({detail})' if detail != '' else ''}", flush=True)
    if not good:
        failures.append(name)


def raw(data, wait=1.0, address=None):
    """Send bytes, return what comes back within a while."""
    out = b""
    try:
        with socket.create_connection(("127.0.0.1", PORT), 2) as s:
            s.settimeout(wait)
            s.sendall(data)
            while part := s.recv(65536):
                out += part
    except OSError:
        pass
    return out


def request(method, path, body=b"", headers=(), wait=2.0):
    lines = [f"{method} {path} HTTP/1.1", f"Host: 127.0.0.1:{PORT}", "Connection: close", f"Content-Length: {len(body)}", *headers]
    reply = raw(("\r\n".join(lines) + "\r\n\r\n").encode() + body, wait)
    return int(reply[9:12]) if reply[:5] == b"HTTP/" else 0, reply


class Socket:
    def __init__(self, address="10.1.0.1", hello=True, origin=None):
        self.s = socket.create_connection(("127.0.0.1", PORT), 3)
        key = base64.b64encode(os.urandom(16)).decode()
        self.s.sendall((f"GET /ws HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\n"
                        f"Sec-WebSocket-Version: 13\r\nOrigin: {origin or f'http://127.0.0.1:{PORT}'}\r\nX-Forwarded-For: {address}\r\n\r\n").encode())
        self.b = b""
        while b"\r\n\r\n" not in self.b:
            part = self.s.recv(4096)
            if not part:
                break
            self.b += part
        head, _, self.b = self.b.partition(b"\r\n\r\n")
        self.open = b" 101 " in head.split(b"\r\n")[0]
        if self.open and hello:
            self.send(type="hello", protocol=PROTOCOL)

    def frame(self, first, data, masked=True, length=None):
        n = len(data) if length is None else length
        size = bytes([n]) if n < 126 else b"\x7e" + struct.pack(">H", n) if n < 65536 else b"\x7f" + struct.pack(">Q", n)
        size = bytes([size[0] | (128 if masked else 0)]) + size[1:]
        self.s.sendall(bytes([first]) + size + (b"\0\0\0\0" if masked else b"") + data)

    def send(self, **message):
        self.frame(0x81, json.dumps(message).encode())

    def frames(self, seconds):
        """Everything that arrives: (opcode, data). Ends early when the server closes."""
        end = time.time() + seconds
        while time.time() < end:
            while len(self.b) >= 2:
                n, at = self.b[1] & 127, 2
                if n == 126:
                    if len(self.b) < 4:
                        break
                    n, at = struct.unpack(">H", self.b[2:4])[0], 4
                elif n == 127:
                    if len(self.b) < 10:
                        break
                    n, at = struct.unpack(">Q", self.b[2:10])[0], 10
                if len(self.b) < at + n:
                    break
                kind, data = self.b[0] & 15, self.b[at:at + n]
                self.b = self.b[at + n:]
                if kind == 9:
                    try:
                        self.frame(0x8A, data)
                    except OSError:  # it hung up meanwhile
                        return
                if kind == 8:
                    return
                yield kind, data
            self.s.settimeout(max(0.01, end - time.time()))
            try:
                part = self.s.recv(65536)
            except TimeoutError:
                return
            except OSError:
                return
            if not part:
                return
            self.b += part


def spec(hz=443_000_000.0, mode="fm", low=-6000.0, high=6000.0):
    return {"freq_hz": hz, "mode": mode, "low_hz": low, "high_hz": high, "quiet_gaps": False, "clarity": {"noise": 0, "tone": 0, "level": 0, "whistle": False}}


class Listener(threading.Thread):
    """An ordinary visitor, who should notice nothing."""

    def __init__(self):
        super().__init__(daemon=True)
        self.socket, self.frames, self.gaps, self.longest, self.stop = Socket("10.9.9.9"), 0, 0, 0.0, False
        self.socket.send(type="open", id=1, spec=spec(), decoder=None)

    def run(self):
        last = when = None
        while not self.stop:
            for kind, data in self.socket.frames(1):
                if kind != 2 or data[0] != 2:
                    continue
                sample, now = struct.unpack("<Q", data[12:20])[0], time.time()
                if last is not None and sample - last != RATE // 25:
                    self.gaps += 1
                if when:
                    self.longest = max(self.longest, now - when)
                last, when = sample, now
                self.frames += 1


def health():
    status, reply = request("GET", "/healthz")
    return json.loads(reply.split(b"\r\n\r\n", 1)[1]) if status == 200 else {"ok": False}


def memory_mb():
    return int(next(l for l in open(f"/proc/{server.pid}/status") if l.startswith("VmRSS")).split()[1]) // 1024


# ---------- the attacks ----------
def many_connections():
    # Some who don't get in are told why, and then nothing more.
    is_in = lambda s: s.open and any(kind == 1 and b'"welcome"' in body for kind, body in s.frames(0.1))
    here = [Socket("10.2.0.1") for _ in range(40)]
    inside = sum(map(is_in, here))
    check("one address gets only a few connections", inside == 8, inside)
    crowd = [Socket(f"10.3.{n // 250}.{n % 250}") for n in range(160)]
    inside = sum(map(is_in, crowd))
    check("the station fills up and says so", 60 <= inside < 100, inside)
    for s in here + crowd:
        s.s.close()


def silent_connections():
    """Slow headers, slow bodies, and doors held open without a word."""
    held = []
    for n in range(300):
        try:
            s = socket.create_connection(("127.0.0.1", PORT), 1)
            s.sendall((b"GET / HTTP/1.1\r\nHost: x\r\n", b"", b"POST /api/sign-in HTTP/1.1\r\nHost: x\r\nContent-Length: 900\r\n\r\n{")[n % 3])
            held.append(s)
        except OSError:
            break
    time.sleep(1)
    check("the listener's page still loads", request("GET", "/", headers=["X-Forwarded-For: 10.8.0.1"], wait=5)[0] in (200, 0), len(held))
    for s in held:
        s.close()
    time.sleep(0.5)
    check("and it loads at once afterwards", request("GET", "/")[0] == 200)


def one_behind_the_proxy():
    """More unfinished requests from one address than the station has room for."""
    held = []
    for _ in range(1500):
        try:
            s = socket.create_connection(("127.0.0.1", PORT), 1)
            s.sendall(f"POST /api/sign-in HTTP/1.1\r\nHost: x\r\nOrigin: http://x\r\nContent-Type: application/json\r\nX-Forwarded-For: 10.8.1.1\r\nContent-Length: 900\r\n\r\n{{".encode())
            held.append(s)
        except OSError:
            break
    loaded = [request("GET", "/", headers=[f"X-Forwarded-For: 10.8.2.{n}"], wait=1)[0] for n in range(20)]
    check("one address can't take the page from the others", loaded.count(200) == 20, f"{loaded.count(200)} of 20, {len(held)} held")
    check("nor their live connection", Socket("10.8.3.1").open)
    for s in held:
        s.close()


def one_home_guessing():
    """From every network a home can have, so that the table of guesses would be full."""
    end, answers, lock = time.time() + 60, [], threading.Lock()
    own = [f"Origin: http://127.0.0.1:{PORT}", "Content-Type: application/json"]
    numbers = iter(range(10_500))
    def guess():
        while time.time() < end:
            with lock:
                n = next(numbers, None)
            if n is None:
                return
            answers.append(request("POST", "/api/sign-in", b'{"key":"wrong"}', own + [f"X-Forwarded-For: 2001:db8:77:{n:x}::1"])[0])
    crowd = [threading.Thread(target=guess) for _ in range(20)]
    for t in crowd:
        t.start()
    for t in crowd:
        t.join()
    good = request("POST", "/api/sign-in", json.dumps({"key": (data / "owner-key").read_text().strip()}).encode(), own + ["X-Forwarded-For: 10.8.4.1"])[0]
    check("a home that guesses doesn't keep the owner out", good == 204 and answers.count(401) <= 40, f"{good}, {len(answers)} guesses, {answers.count(401)} looked at")


def many_guesses():
    """Pass-phrases from hundreds of addresses at once. Checking each one takes 19 MB and some time."""
    before, answers = memory_mb(), []
    body = json.dumps({"name": "Owner", "key": "a guess that is long enough"}).encode()
    def guess(n):
        answers.append(request("POST", "/api/sign-in", body, [f"Origin: http://127.0.0.1:{PORT}", "Content-Type: application/json", f"X-Forwarded-For: 10.9.{n // 250}.{n % 250}"], wait=12)[0])
    crowd = [threading.Thread(target=guess, args=(n,)) for n in range(400)]
    for t in crowd:
        t.start()
    time.sleep(1)
    grown = memory_mb() - before
    start = time.time()
    good = request("POST", "/api/sign-in", json.dumps({"key": (data / "owner-key").read_text().strip()}).encode(), [f"Origin: http://127.0.0.1:{PORT}", "Content-Type: application/json"])[0]
    took = time.time() - start
    for t in crowd:
        t.join()
    check("hundreds who guess at once get in nowhere", set(answers) <= {401, 503}, {a: answers.count(a) for a in set(answers)})
    check("and cost little memory", grown < 120, f"{grown} MB")
    check("while the owner's key works at once", good == 204 and took < 1, f"{good}, {took:.2f} s")


def programs_from_outside():
    """They never load the page."""
    ends = []
    for n in range(40):
        s = Socket("203.0.113.7")
        ends.append(s.open and any(kind == 1 and b'"welcome"' in body for kind, body in s.frames(0.3)))
        s.s.close()
    check("programs that never load the page hear nothing", not any(ends), sum(ends))
    check("and are refused at the door after a while", not Socket("203.0.113.7").open)
    status, page = request("GET", "/", headers=["X-Forwarded-For: 203.0.113.8"])
    check("whoever loads it comes in", status == 200 and Socket("203.0.113.8").open and any(b'"welcome"' in body for kind, body in Socket("203.0.113.8").frames(1) if kind == 1))


def broken_frames():
    def hurt(first, data, **more):
        s = Socket(f"10.4.0.{random.randrange(250)}")
        try:
            s.frame(first, data, **more)
        except OSError:
            pass
        for _ in s.frames(0.2):
            pass
        s.s.close()
    hurt(0x81, b"\xff\xfe\xfd")                       # not text
    hurt(0x81, b"{}", masked=False)                   # not allowed from a browser
    hurt(0x81, b"x", length=1 << 62)                  # a very long message, it says
    hurt(0x81, b"[" * 4000)                           # deep nesting
    hurt(0x81, b"a" * 60_000)                         # longer than any message
    hurt(0xF1, b"x"), hurt(0x83, b"x"), hurt(0x89, b"p" * 200)
    for _ in range(40):
        hurt(random.randrange(256), os.urandom(random.randrange(120)))
    s = Socket("10.4.1.1")
    for _ in range(3000):                             # one message in endless pieces
        try:
            s.frame(0x01 if _ == 0 else 0x00, b"abcdefgh")
        except OSError:
            break
    check("broken frames change nothing", health()["ok"])


def nonsense():
    odd = [0, -1, 1, 1e308, -1e308, 1e-308, 2**31, 2**32, 2**53, "", "x" * 3000, "\u202e\0", None, True, [], {}, [[]] * 50, 443e6, "dmr", "fm"]
    kinds = ["hello", "open", "change", "close", "view", "traces", "seek", "pause", "again", "ask_band", "vote", "search", "say", "unsay", "elsewhere"]
    fields = ["id", "spec", "decoder", "low_hz", "high_hz", "columns", "seconds_ago", "on", "seconds", "band", "ask", "yes", "query", "name", "text", "line", "protocol", "places", "play", "only", "still_here", "serial", "spots"]
    sent = 0
    for n in range(60):
        s = Socket(f"10.5.0.{n}")
        for _ in range(25):
            message = {"type": random.choice(kinds)}
            for f in random.sample(fields, random.randrange(6)):
                message[f] = random.choice(odd)
            if random.random() < .2:
                message = {"type": "traces", "serial": random.choice((0, 7, 2**32 - 1)), "spots": [
                    {"freq_hz": random.choice((443e6, 0, -1, 1e300, 2**53)), "width_hz": random.choice((50, 100.5, 4000, 0, -1, 1e30, 1e300))} for _ in range(random.choice((1, 32, 33, 60)))]}
            elif random.random() < .5:
                message = {"type": random.choice(("open", "change")), "id": random.choice((1, 2, 4294967295)), "decoder": random.choice((None, "ft8", "captions", "psk31", "nope", "../x")),
                           "spec": spec(random.choice((443e6, 443.05e6, 0.0, -1.0, 1e300)), random.choice(("fm", "usb", "cw", "am", "wfm", "dmr", "hd1", "drm")), random.choice((-6000.0, 6000.0, -1e30)), random.choice((6000.0, 0.0, 1e30)))}
                if message["type"] == "change":
                    del message["decoder"]
            try:
                s.send(**message)
                sent += 1
            except OSError:
                break
        for _ in s.frames(0.02):
            pass
        s.s.close()
    check("nonsense messages change nothing", health()["ok"], f"{sent} sent")


def unreasonable_traces():
    """What is refused says why, and what is allowed comes back with its number."""
    s = Socket("10.5.1.1")
    good = [{"freq_hz": 443e6, "width_hz": 100}]
    s.send(type="traces", serial=5, spots=good)
    for spots in (good * 33, [{"freq_hz": -1, "width_hz": 100}], [{"freq_hz": 443e6, "width_hz": 1e30}], [{"freq_hz": 443e6, "width_hz": 1e300}]):
        s.send(type="traces", serial=6, spots=spots)
    got = list(s.frames(1.5))
    why = [json.loads(body)["message"] for kind, body in got if kind == 1 and b'"error"' in body]
    serials = [struct.unpack("<I", body[4:8])[0] for kind, body in got if kind == 2 and body[0] == 4]
    check("impossible traces are refused with the reason", len(why) == 4 and "33 traces were asked for" in why[0], why)
    check("and the good ones go on", len(serials) >= 6 and set(serials) == {5}, len(serials))
    s.s.close()


def flood():
    crowd = [Socket(f"10.6.0.{n}") for n in range(12)]
    end = time.time() + 6
    count = 0
    while time.time() < end:
        for s in crowd:
            try:
                s.s.settimeout(0.05)
                s.send(type="view", low_hz=442.9e6 + random.random() * 1e4, high_hz=443.1e6, columns=2048)
                s.send(type="open", id=random.randrange(9), spec=spec(443e6 + random.randrange(-90, 90) * 1000), decoder=random.choice((None, "psk31", "ft8")))
                s.send(type="traces", serial=count, spots=[{"freq_hz": 443e6 + random.randrange(-120, 120) * 1000, "width_hz": random.choice((50, 4000))} for _ in range(32)])
                s.send(type="seek", seconds_ago=random.random() * 9)
                s.send(type="search", query="a")
                s.send(type="say", name="x", text="y")
                count += 6
            except OSError:
                pass
    check("a flood of wishes is held back", health()["ok"], f"{count} sent")
    for s in crowd:
        s.s.close()


def hoppers():
    """They run between the two radios as fast as they can, and open receivers on the way."""
    crowd = [Socket(f"10.7.1.{n}") for n in range(12)]
    bands = [r["band"] for r in health()["radios"]]
    end, count = time.time() + 6, 0
    while time.time() < end:
        for s in crowd:
            try:
                s.s.settimeout(0.05)
                s.send(type="ask_band", band=random.choice((*bands, bands[1], "20m")))
                s.send(type="open", id=random.randrange(9), spec=spec(random.choice((443e6, 145e6)) + random.randrange(-90, 90) * 1000), decoder=random.choice((None, "psk31")))
                s.send(type="seek", seconds_ago=random.random() * 5)
                s.send(type="vote", ask=random.randrange(2**21), yes=True)
                count += 4
            except OSError:
                pass
    check("running between the radios changes nothing", health()["ok"] and [r["band"] for r in health()["radios"]] == bands, f"{count} sent")
    for s in crowd:
        s.s.close()


def deaf_listeners():
    """They ask for everything and read nothing."""
    before = memory_mb()
    deaf = []
    for n in range(60):
        s = Socket(f"10.7.0.{n}")
        if s.open:
            s.send(type="view", low_hz=442.9e6, high_hz=443.1e6, columns=2048)
            s.send(type="traces", serial=1, spots=[{"freq_hz": 442.9e6 + n * 6000, "width_hz": 3000} for n in range(32)])
            for k in range(4):
                s.send(type="open", id=k, spec=spec(443e6 + k * 9000), decoder=None)
            deaf.append(s)
    time.sleep(8)
    grown = memory_mb() - before
    check("those who never read cost little memory", grown < 150, f"{grown} MB for {len(deaf)}")
    for s in deaf:
        s.s.close()


def locked_doors():
    own = [f"Origin: http://127.0.0.1:{PORT}"]
    closed = []
    for method, path in (("GET", "/api/radios"), ("PUT", "/api/radios"), ("POST", "/api/radios/import"), ("GET", "/api/overview"), ("POST", "/api/check"), ("GET", "/api/station"), ("PUT", "/api/station"), ("PATCH", "/api/station"), ("GET", "/api/options"), ("PUT", "/api/options"), ("GET", "/api/listeners"),
                         ("POST", "/api/listeners"), ("POST", "/api/bookmarks"), ("POST", "/api/bookmarks/import"), ("POST", "/api/guide"), ("POST", "/api/gallery"), ("POST", "/api/themes?name=x"), ("DELETE", "/api/themes/x"),
                         ("GET", "/api/people"), ("POST", "/api/people"), ("GET", "/api/door"), ("PUT", "/api/door"), ("POST", "/api/door/countries"), ("PUT", "/api/station/secrets"), ("GET", "/api/elsewhere"), ("PUT", "/api/elsewhere"), ("POST", "/api/elsewhere/map"), ("GET", "/api/elsewhere/never"), ("PUT", "/api/elsewhere/never")):
        closed.append(request(method, path, b"{}", own)[0] == 401)
        closed.append(request(method, path, b"{}", own + ["Cookie: cqusdr_session=" + "0" * 64])[0] == 401)
    check("everything of the owner's is locked", all(closed), len(closed))
    key = (data / "owner-key").read_text().strip().encode()
    found = [p for p in ("/../owner-key", "/%2e%2e/owner-key", "/themes/../../owner-key", "/themes/..%2f..%2fowner-key", "/v-x/../../config.toml", "//etc/passwd", "/themes//etc/passwd", "/themes/x/..%2f..%2fowner-key", "/map/..%2fowner-key", "/api/gallery/..%2f..%2fowner-key", "/\0", "/" + "a" * 7000)
             if key in (r := request("GET", p)[1]) or b"root:" in r]
    check("no path leads to a file it should not", not found, found or "")
    evil = [f"Origin: https://evil.example"]
    body = json.dumps({"key": key.decode()}).encode()
    status = request("POST", "/api/sign-in", body, evil + ["Content-Type: application/json"])[0]
    check("another site can't sign anyone in, or connect", status == 403 and not Socket("10.8.1.1", origin="https://evil.example").open, status)
    tries = [request("POST", "/api/sign-in", b'{"key":"guess"}', own + ["Content-Type: application/json", "X-Forwarded-For: 10.8.2.1"])[0] for _ in range(30)]
    check("guessing the key is stopped soon", tries.count(401) <= 10 and tries[-1] == 429, tries.count(401))
    names = json.dumps({"name": "Owner", "key": "a guess that is long enough"}).encode()
    tries = [request("POST", "/api/sign-in", names, own + ["Content-Type: application/json", "X-Forwarded-For: 10.8.2.2"])[0] for _ in range(30)]
    check("guessing a pass-phrase is stopped as soon", tries.count(401) <= 10 and tries[-1] == 429, tries.count(401))
    big = request("POST", "/api/sign-in", b"x" * 3_000_000, own + ["Content-Type: application/json"])[0]
    check("a huge body is refused", big in (0, 400, 413), big)


# ---------- a second station, with every rule for visitors on ----------
def load_page(address):
    return request("GET", "/", headers=[f"X-Forwarded-For: {address}"])[0]


def is_heard(address, seconds=0.5):
    try:
        s = Socket(address)
    except OSError:
        return False
    heard = s.open and any(kind == 1 and b'"welcome"' in body for kind, body in s.frames(seconds))
    s.s.close()
    return heard


def strict_station():
    """Ten seconds of listening, one country, and people who help."""
    global server
    strict = pathlib.Path(work.name) / "strict"
    strict.mkdir()
    (strict / "config.toml").write_text(settings)
    # Documentation addresses, in countries we made up for them.
    registry = strict / "registry"
    registry.write_text("2|test|20260101|3|19700101|20260101|+0000\n"
                        "test|AA|ipv4|198.51.100.0|256|20200101|allocated\ntest|AA|ipv6|2001:db8::|33|20200101|allocated\ntest|BB|ipv4|203.0.113.0|256|20200101|allocated\n")
    subprocess.run([sys.executable, ROOT / "tools/countries.py", strict / "countries.bin", registry], check=True, stdout=log)
    registry.unlink()
    (strict / "door.json").write_text(json.dumps({"listen_s": 10, "pause_s": 600, "which": "only", "countries": ["AA"]}))
    program = ROOT / "target/release/cqusdr"
    server = subprocess.Popen([program, "--file", recording, "--listen", f"127.0.0.1:{PORT}", "--history-gb", "0.1", "--data", strict], stdout=log, stderr=log, env=ENVIRONMENT)
    for _ in range(50):
        time.sleep(0.1)
        if request("GET", "/healthz")[0]:
            break

    check("someone from the right country comes in", load_page("198.51.100.1") == 200 and is_heard("198.51.100.1"))
    tricks = ("203.0.113.1", "198.51.100.1, 203.0.113.1", "127.0.0.1, 203.0.113.1", "192.168.1.5,203.0.113.1", "::ffff:203.0.113.1", "8.8.8.8", "2001:4860::1")
    got_in = [t for t in tricks if load_page(t) == 200 and is_heard(t)]
    check("nobody else does, whatever they say of themselves", not got_in, got_in)

    long = Socket("198.51.100.2") if load_page("198.51.100.2") == 200 else None
    start = time.time()
    for _ in long.frames(25):
        pass
    stayed = time.time() - start
    check("time to listen runs out", 8 < stayed < 20, f"{stayed:.0f} s")
    check("coming back at once doesn't help", not any(is_heard("198.51.100.2", 0.2) for _ in range(15)))
    six = [f"2001:db8:0:{n:x}::1" for n in range(12)]
    first = Socket(six[0]) if load_page(six[0]) == 200 else None
    check("someone with IPv6 comes in", first and first.open)
    for _ in first.frames(25):
        pass
    check("nor does another address of the same home", not any(is_heard(a, 0.2) for a in six if load_page(a) == 200))

    own = [f"Origin: http://127.0.0.1:{PORT}", "Content-Type: application/json"]
    def sign_in(**who):
        status, reply = request("POST", "/api/sign-in", json.dumps(who).encode(), own)
        cookies = [l.split(b": ", 1)[1].split(b";")[0].decode() for l in reply.split(b"\r\n") if l.lower().startswith(b"set-cookie: cqusdr_session=")]
        return own + [f"Cookie: {cookies[0]}"] if status == 204 and cookies else None
    owner = sign_in(key=(strict / "owner-key").read_text().strip())
    added = request("POST", "/api/people", json.dumps({"do": "add", "name": "Hana", "rank": "helper", "key": "seven quiet geese"}).encode(), owner, wait=5)[0]
    helper = sign_in(name="Hana", key="seven quiet geese")
    check("a helper signs in", added == 200 and helper, added)
    doors = [(m, p, request(m, p, b"{}", helper or own)[0]) for m, p in (
        ("GET", "/api/radios"), ("PUT", "/api/radios"), ("POST", "/api/radios/import"), ("GET", "/api/overview"), ("POST", "/api/check"), ("GET", "/api/station"), ("PUT", "/api/station"), ("PATCH", "/api/station"), ("GET", "/api/options"), ("PUT", "/api/options"), ("PUT", "/api/station/secrets"),
        ("GET", "/api/people"), ("POST", "/api/people"), ("GET", "/api/door"), ("PUT", "/api/door"), ("POST", "/api/door/countries"), ("POST", "/api/themes?name=x"), ("DELETE", "/api/themes/x"), ("POST", "/api/gallery"), ("POST", "/api/guide"), ("GET", "/api/changes"), ("POST", "/api/backup"))]
    check("and opens nothing of the owner's", all(status in (401, 403) for *_, status in doors), [d for d in doors if d[2] not in (401, 403)] or len(doors))
    lists = [request("POST", "/api/door/countries", body, owner, wait=5)[0] for body in (b"", b"CQC1", b"CQC1" + b"\xff" * 12, b"CQC1" + os.urandom(100_000), struct.pack("<4sIII", b"CQC1", 1, 1 << 31, 1 << 31))]
    check("a broken list of countries is refused", all(400 <= s < 500 for s in lists), lists)
    check("and the good one still counts", not is_heard("203.0.113.9") and load_page("203.0.113.9") == 200)

    end = time.time() + 5
    def hammer(n):
        while time.time() < end:
            request("GET", "/", headers=[f"X-Forwarded-For: 198.51.100.{100 + n}"])
    crowd = [threading.Thread(target=hammer, args=(n,)) for n in range(20)]
    for t in crowd:
        t.start()
    saved = pathlib.Path(work.name) / "saved.tar"
    backup = subprocess.run([program, "--backup", saved, "--data", strict], stdout=log, stderr=log, env=ENVIRONMENT).returncode
    again = subprocess.run([program, "--file", recording, "--listen", "127.0.0.1:0", "--data", strict], stdout=log, stderr=log, timeout=20).returncode
    over = subprocess.run([program, "--restore", saved, "--overwrite", "--data", strict], stdout=log, stderr=log, timeout=20).returncode
    for t in crowd:
        t.join()
    check("a backup can be made meanwhile, for the owner's eyes only", backup == 0 and saved.stat().st_mode & 0o777 == 0o600)
    ask = f"POST /api/backup HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nContent-Length: 0\r\n"
    elsewhere = raw((ask + "Origin: http://evil.example\r\n" + owner[-1] + "\r\nConnection: close\r\n\r\n").encode(), 5)
    check("another site can't have the owner's browser save one", elsewhere[9:12] == b"403" and b"cqusdr-backup" not in elsewhere, elsewhere[:200])
    # Many at once, half of which hang up without reading.
    answers = []
    def save(n):
        if n % 2:
            with socket.create_connection(("127.0.0.1", PORT), 5) as s:
                s.sendall((ask + "\r\n".join(owner) + "\r\n\r\n").encode())
        else:
            answers.append(request("POST", "/api/backup", headers=owner, wait=5)[0])
    savers = [threading.Thread(target=save, args=(n,)) for n in range(20)]
    for t in savers:
        t.start()
    for t in savers:
        t.join()
    time.sleep(0.5)
    last = request("POST", "/api/backup", headers=owner, wait=5)
    check("the owner's page saves one at a time, whoever hangs up", set(answers) <= {200, 429} and last[0] == 200 and b"cqusdr-backup" in last[1], (answers, last[0]))
    check("and nothing of it stays in the folder", not list(strict.glob("settings-copy*")), sorted(p.name for p in strict.iterdir()))
    check("a second server or a restore in the same folder is refused", again and over, f"{again}, {over}")
    check("the strict station still runs", server.poll() is None and health()["ok"])


# ---------- a proxy on this computer that isn't listed, with many and with few files ----------
def unlisted_proxy(files):
    """Everyone behind it has its address. One of them, or the proxy itself, takes all that address can have."""
    global server
    folder = pathlib.Path(work.name) / f"unlisted-{files}"
    folder.mkdir()
    (folder / "config.toml").write_text(settings.replace('trusted_proxies = ["127.0.0.1"]', "trusted_proxies = []"))
    few = lambda: resource.setrlimit(resource.RLIMIT_NOFILE, (files, files))
    server = subprocess.Popen([ROOT / "target/release/cqusdr", "--file", recording, "--listen", f"127.0.0.1:{PORT}", "--history-gb", "0.1", "--data", folder], stdout=log, stderr=log, env=ENVIRONMENT, preexec_fn=few)
    for _ in range(50):
        time.sleep(0.1)
        if request("GET", "/healthz")[0]:
            break
    own = [f"Origin: http://127.0.0.1:{PORT}", "Content-Type: application/json", "X-Forwarded-For: 203.0.113.9"]
    reply = request("POST", "/api/sign-in", json.dumps({"key": (folder / "owner-key").read_text().strip()}).encode(), own)[1]
    cookie = [l.split(b": ", 1)[1].split(b";")[0].decode() for l in reply.split(b"\r\n") if l.lower().startswith(b"set-cookie: cqusdr_session=")][0]

    def hold(words):
        """As long as they are taken. Those that are hung up on are counted out."""
        held = []
        for _ in range(600):
            try:
                s = socket.create_connection(("127.0.0.1", PORT), 1)
                s.sendall(words)
                held.append(s)
            except OSError:
                pass
        time.sleep(0.5)
        here = 0
        for s in held:
            s.setblocking(False)
            try:
                here += s.recv(1, socket.MSG_PEEK) != b""
            except BlockingIOError:
                here += 1
            except OSError:
                pass
        return held, here

    def let_go(held):
        for s in held:
            s.close()
        time.sleep(0.5)

    def from_elsewhere():
        """Another computer, which has another address."""
        try:
            with socket.create_connection(("127.0.0.1", PORT), 2, ("127.0.0.2", 0)) as s:
                s.settimeout(3)
                s.sendall(b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
                return s.recv(12) == b"HTTP/1.1 200"
        except OSError:
            return False

    # A proxy opens one connection for each request, which here never ends, and hangs up once it is refused.
    stuck = b"POST /api/sign-in HTTP/1.1\r\nHost: x\r\nOrigin: http://x\r\nContent-Type: application/json\r\nX-Forwarded-For: 203.0.113.66\r\nContent-Length: 900\r\nConnection: close\r\n\r\n{"
    held, _ = hold(stuck)
    check(f"{files} files: one behind an unlisted proxy doesn't keep the owner out", request("GET", "/", headers=[*own, f"Cookie: {cookie}"])[0] == 200)
    check(f"{files} files: nor anybody who comes another way", from_elsewhere())
    let_go(held)
    held, here = hold(b"")
    check(f"{files} files: one address can't have all connections", from_elsewhere(), here)
    let_go(held)
    check(f"{files} files: and afterwards all is well", request("GET", "/")[0] == 200 and server.poll() is None)
    server.terminate()
    server.wait(10)


# ---------- a server and its listener ----------
resource.setrlimit(resource.RLIMIT_NOFILE, (4096, resource.getrlimit(resource.RLIMIT_NOFILE)[1]))
PROTOCOL = int(re.search(r"PROTOCOL_VERSION\b[^=]*= (\d+)", next(ROOT.glob("web/protocol.[jt]s")).read_text())[1])
RATE = 250_000
# As the services and the image run it, or what threads keep for themselves counts as growth.
ENVIRONMENT = {**os.environ, "MALLOC_ARENA_MAX": "8"}
work = tempfile.TemporaryDirectory(prefix="cqusdr-attack-")
data = pathlib.Path(work.name) / "data"
data.mkdir()
recording = pathlib.Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else pathlib.Path(work.name) / "noise-443000kHz-250k.cs16"
if len(sys.argv) == 1:
    array.array("h", (int(random.gauss(0, 300)) for _ in range(RATE * 2 * 4))).tofile(open(recording, "wb"))
second = pathlib.Path(work.name) / "noise-145000kHz-250k.cs16"  # another radio
array.array("h", (int(random.gauss(0, 300)) for _ in range(RATE * 2 * 4))).tofile(open(second, "wb"))
settings = (ROOT / "crates/server/src/default-config.toml").read_text().replace("trusted_proxies = []", 'trusted_proxies = ["127.0.0.1"]')
(data / "config.toml").write_text(settings)
log = open(data / "log", "w+")
server = subprocess.Popen([ROOT / "target/release/cqusdr", "--file", recording, "--file", second, "--listen", f"127.0.0.1:{PORT}", "--history-gb", "0.1", "--data", data], stdout=log, stderr=log, env=ENVIRONMENT)
try:
    for _ in range(50):
        time.sleep(0.1)
        if request("GET", "/healthz")[0]:
            break
    listener = Listener()
    listener.start()
    time.sleep(2)
    start = memory_mb()
    for attack in (locked_doors, many_guesses, programs_from_outside, broken_frames, nonsense, unreasonable_traces, many_connections, silent_connections, one_behind_the_proxy, one_home_guessing, flood, hoppers, deaf_listeners):
        attack()
        time.sleep(0.5)
    time.sleep(2)
    now = health()
    check("the server still runs and all is well", server.poll() is None and now["ok"], now.get("radio", {}).get("trouble") or "")
    check("everyone who attacked is gone", now["listeners"] == 1 and now["decoders"] <= 1 and now["extra_playheads"] == 0, {k: now[k] for k in ("listeners", "decoders", "extra_playheads")})
    missed = [r["skipped_samples"] for r in now["radios"]]
    check("the radios missed nothing", len(missed) == 2 and not any(missed), missed)
    check("the ordinary listener noticed nothing", listener.frames > 300 and listener.gaps == 0 and listener.longest < 1.0,
          f"{listener.frames} pieces of sound, {listener.gaps} jumps, longest wait {listener.longest:.2f} s")
    check("memory came back", memory_mb() - start < 200, f"{start} MB before, {memory_mb()} MB after")
    server.terminate()
    server.wait(10)
    unlisted_proxy(4096)
    unlisted_proxy(440)  # 100 for listeners, 300 for other things, so few are left for loading the page
    strict_station()
    log.seek(0)
    words = log.read()
    check("nothing crashed on the way", "panicked" not in words and "crashed" not in words, words[words.find("panicked") - 200:][:400] if "panicked" in words else "")
finally:
    server.terminate()
    server.wait(10)
    work.cleanup()
print(f"\n{len(failures)} failed" if failures else "\nall held")
sys.exit(bool(failures))
