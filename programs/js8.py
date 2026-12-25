#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Reads JS8 from a recording: js8.py RECORDING.wav

Prints a line for each message: time, strength, delay, audio frequency, a "+"
where a message begins, and its words. It uses js8py, which is under the GPL,
and so is this file, unlike the rest of cqusdr, which only runs it.
"""
import subprocess, sys

from js8py import Js8

sys.stdout.reconfigure(encoding="utf-8")
run = subprocess.run(["js8", "--js8", "-b", "A", "-d", "3", sys.argv[1]], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
for line in run.stdout.decode("ascii", "replace").splitlines():
    if len(line) < 46 or not line[:6].isdigit():
        continue
    try:
        frame = Js8().parse_message(line)
        words = " ".join(str(frame).replace("♢", " ").split())  # the sign for "end of message"
        begins = "+" if int(frame.thread_type) & 1 else "-"  # js8py leaves this number as text
    except Exception:  # whatever a damaged message may cause
        continue
    if words:
        print(f"{line[:6]} {frame.db:.0f} {frame.dt:.1f} {frame.freq} {begins} {words}", flush=True)
