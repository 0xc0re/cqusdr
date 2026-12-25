#!/usr/bin/env python3
"""A listener behind a slow or far line, and how late everything gets there.

    tools/slow_line.py PORT KBIT DELAY_MS [--seconds N] [--receivers N] [--held KB] [--columns N]

The server is at PORT on this computer. The line in front of it carries KBIT thousand bits
a second towards the listener, takes DELAY_MS each way, and holds up to KB of what doesn't
fit, as a router or a proxy does. Prints numbers only, never what is heard.
"""
import argparse, base64, collections, json, os, socket, struct, threading, time

PIECE = 1448


class Line:
    """Passes connections on to a port here, slowly. Everyone on it shares its speed."""

    def __init__(self, port, kbit, delay_ms, held_kb=16):
        self.port, self.rate, self.delay, self.held = port, kbit * 125, delay_ms / 1000, held_kb * 1024
        self.free, self.lock = 0.0, threading.Lock()
        self.door = socket.create_server(("127.0.0.1", 0))
        self.at = self.door.getsockname()[1]
        threading.Thread(target=self.accept, daemon=True).start()

    def accept(self):
        while True:
            try:
                near, _ = self.door.accept()
            except OSError:
                return
            far = socket.socket()
            # The system would hold more than the line does.
            far.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 8192)
            far.connect(("127.0.0.1", self.port))
            for s in (near, far):
                s.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            self.carry(far, near, self.rate)
            self.carry(near, far, None)

    def carry(self, source, sink, rate):
        waiting, under_way, change = collections.deque(), collections.deque(), threading.Condition()
        held = 0

        def take():
            nonlocal held
            data = b"x"
            while data:
                with change:
                    change.wait_for(lambda: held < self.held)
                try:
                    data = source.recv(PIECE)
                except OSError:
                    data = b""
                with change:
                    held += len(data)
                    waiting.append((time.monotonic(), data))
                    change.notify_all()

        def squeeze():
            nonlocal held
            data = b"x"
            while data:
                with change:
                    change.wait_for(lambda: waiting)
                    came, data = waiting.popleft()
                through = came
                if rate:
                    with self.lock:
                        through = self.free = max(came, self.free) + len(data) / rate
                    time.sleep(max(0, through - time.monotonic()))
                with change:
                    held -= len(data)
                    under_way.append((through + self.delay, data))
                    change.notify_all()

        def deliver():
            data = b"x"
            while data:
                with change:
                    change.wait_for(lambda: under_way)
                    due, data = under_way.popleft()
                time.sleep(max(0, due - time.monotonic()))
                try:
                    sink.sendall(data) if data else sink.shutdown(socket.SHUT_WR)
                except OSError:
                    return

        for work in (take, squeeze, deliver):
            threading.Thread(target=work, daemon=True).start()

    def close(self):
        self.door.close()


def listen(port, seconds, receivers=1, columns=2048):
    """Listen as the page does. Returns for rows and sound how late each came, in seconds:
    a list of (seconds since the start, late), and the seconds of sound that went missing, with when."""
    s = socket.create_connection(("127.0.0.1", port), timeout=30)
    lines = ["GET /ws HTTP/1.1", f"Host: 127.0.0.1:{port}", f"Origin: http://127.0.0.1:{port}", "Upgrade: websocket", "Connection: Upgrade",
             f"Sec-WebSocket-Key: {base64.b64encode(os.urandom(16)).decode()}", "Sec-WebSocket-Version: 13"]
    s.sendall(("\r\n".join(lines) + "\r\n\r\n").encode())
    f = s.makefile("rb")
    while f.readline() not in (b"\r\n", b""):
        pass

    def frame(kind, data):
        head = bytes([128 | kind, 128 | len(data)]) if len(data) < 126 else bytes([128 | kind, 254]) + struct.pack(">H", len(data))
        s.sendall(head + bytes(4) + data)

    def say(**message):
        frame(1, json.dumps(message).encode())

    say(type="hello", protocol=10)
    start, epoch, last, clarity = time.time(), None, {}, {"noise": 60, "tone": 36, "level": 54, "whistle": True}
    out = {"rows": [], "sound": [], "old_rows": 0, "last_old_row": 0, "missing": [], "bytes": 0}
    while time.time() - start < seconds:
        head = f.read(2)
        if len(head) < 2:
            raise SystemExit("the server hung up")
        size = head[1] & 127
        if size > 125:
            size = int.from_bytes(f.read(2 if size == 126 else 8), "big")
        data, kind, now = f.read(size), head[0] & 15, time.time()
        out["bytes"] += size
        if kind == 9:
            frame(10, data)
        elif kind == 8:
            raise SystemExit(f"the server ended it: {data[2:].decode()}")
        elif kind == 1:
            m = json.loads(data)
            if m["type"] == "welcome":
                epoch, band = m["epoch"], next(b for b in m["bands"] if b["id"] == m["band"])
                say(type="view", low_hz=band["low_hz"], high_hz=band["high_hz"], columns=columns)
                for i in range(receivers):
                    say(type="open", id=i + 1, spec={"freq_hz": band["low_hz"] + 50_000 + i * 60_000, "mode": "lsb", "low_hz": -2700, "high_hz": -200, "quiet_gaps": False, "clarity": clarity})
        elif epoch:
            what, count, stream, sample = data[0], *struct.unpack("<HI", data[2:8]), struct.unpack("<Q", data[12:20])[0]
            late = now - epoch["started_ms"] / 1000 - sample / epoch["rate"]
            if what == 1 and stream == 1:
                out["old_rows"] += 1
                out["last_old_row"] = now - start
            elif what == 1:
                out["rows"].append((now - start, late))
            elif what == 2:
                out["sound"].append((now - start, late))
                missed = (sample - last.get(stream, sample)) / epoch["rate"]
                assert missed > -0.001, "sound came in the wrong order"
                if missed > 0.001:
                    out["missing"].append((now - start, missed))
                last[stream] = sample + count * epoch["rate"] // 12_000
    s.close()
    return out


def worst(late, after=10):
    """The usual and the longest delay after the first seconds."""
    v = sorted(x for at, x in late if at > after) or [float("inf")]
    return v[len(v) // 2], v[-1]


def words(out, seconds, after=10):
    (a, b), (c, d) = worst(out["sound"], after), worst(out["rows"], after)
    rows = sum(at > after for at, _ in out["rows"]) / (seconds - after)
    gone, lost = (sum(m for at, m in out["missing"] if (at > after) == late) for late in (False, True))
    return (f"sound {a:.2f} s late, {b:.2f} at most, {gone:.2f} s missing in the first {after} s and {lost:.2f} later; waterfall {c:.2f} s late, {d:.2f} at most, {rows:.1f} rows a second; "
            f"{out['old_rows']} earlier rows by {out['last_old_row']:.1f} s; {out['bytes'] / seconds / 125:.0f} kbit/s")


if __name__ == "__main__":
    options = argparse.ArgumentParser()
    for name in ("port", "kbit", "delay"):
        options.add_argument(name, type=int)
    for name, usual in (("--seconds", 40), ("--receivers", 1), ("--held", 16), ("--columns", 2048)):
        options.add_argument(name, type=int, default=usual)
    o = options.parse_args()
    line = Line(o.port, o.kbit, o.delay, o.held)
    print(words(listen(line.at, o.seconds, o.receivers, o.columns), o.seconds))
