#!/usr/bin/env python3
"""Stands in for soapy_connector: made-up samples on one port, commands on the other.

Writes its number and arguments to the file "started" beside it, and the names of what is in its environment to "given".
"""
import array
import os
import pathlib
import random
import socket
import sys
import threading
import time

args = dict(a.split("=", 1) if "=" in a and a.startswith("--") else (a, b) for a, b in zip(sys.argv[1:], sys.argv[2:] + [""]) if a.startswith("--"))
with open(pathlib.Path(__file__).parent / "started", "a") as log:
    log.write(f"{os.getpid()} {' '.join(sys.argv[1:])}\n")
with open(pathlib.Path(__file__).parent / "given", "w") as given:
    given.write("\n".join(sorted(os.environ)))
print("<b>made up</b> connector is ready", flush=True)
rate = [int(args["--samplerate"])]


def listen(port):
    s = socket.socket()
    s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    s.bind(("127.0.0.1", int(port)))
    s.listen()
    return s


def commands(s):
    for line in s.makefile():
        key, _, value = line.strip().partition(":")
        if key == "samp_rate":
            rate[0] = int(value)


def control(s):
    while True:
        threading.Thread(target=commands, args=(s.accept()[0],), daemon=True).start()


threading.Thread(target=control, args=(listen(args["--control"]),), daemon=True).start()
noise = array.array("f", (random.gauss(0, 0.01) for _ in range(20_000))).tobytes()
data = listen(args["--port"])
while True:
    client = data.accept()[0]
    begun, sent = time.monotonic(), 0
    try:
        while True:
            due = int((time.monotonic() - begun) * rate[0])
            while sent < due:
                client.sendall(noise)
                sent += len(noise) // 8
            time.sleep(0.01)
    except OSError:
        pass
