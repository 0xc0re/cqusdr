#!/usr/bin/env python3
"""Runs a server of its own for a day with listeners coming and going, and
writes down every minute how it is doing.

    tools/soak.py RECORDING.cs16[,ANOTHER.cs16] FOLDER [HOURS]     run, with a radio for each
    tools/soak.py report FOLDER                     what happened so far
"""
import json, os, pathlib, random, subprocess, sys, time, urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
PORT = 8124


def report(folder):
    rows = [json.loads(line) for line in open(folder / "minutes.jsonl")]
    if not rows:
        return print("nothing yet")
    hours = (rows[-1]["time"] - rows[0]["time"]) / 3600
    first, last = rows[min(30, len(rows) - 1)], rows[-1]
    log = (folder / "server.log").read_text()
    print(f"{hours:.1f} hours, {len(rows)} looks, {sum(not r['ok'] for r in rows)} times unwell, {last['skipped']} samples skipped")
    print(f"memory {first['mb']} MB after half an hour, {last['mb']} MB now, most {max(r['mb'] for r in rows)} MB")
    print(f"threads {first['threads']} then, {last['threads']} now; open files {first['files']} then, {last['files']} now")
    print(f"busiest {max(r['busy'] for r in rows):.2f}; {last['visits']} visits, {last['failed']} of them failed; {log.count('panicked')} crashes, {log.count('ERROR')} errors, {log.count('WARN')} warnings")


def run(recordings, folder, hours):
    folder.mkdir(parents=True, exist_ok=True)
    program = folder / "cqusdr"  # its own copy, so that building again changes nothing
    program.write_bytes((ROOT / "target/release/cqusdr").read_bytes())
    client = folder / "client"
    client.write_bytes((ROOT / "target/release/examples/client").read_bytes())
    program.chmod(0o755), client.chmod(0o755)
    log = open(folder / "server.log", "w")
    server = subprocess.Popen([program, *(a for r in recordings for a in ("--file", r)), "--listen", f"127.0.0.1:{PORT}", "--history-gb", "0.5", "--data", folder / "data"], stdout=log, stderr=log)
    centers = [float(r.name.split("-")[1].removesuffix("kHz")) * 1000 for r in recordings]
    guests, visits, failed, end = [], 0, 0, time.time() + hours * 3600
    try:
        with open(folder / "minutes.jsonl", "a") as out:
            while time.time() < end and server.poll() is None:
                minute = time.time() + 60
                while time.time() < minute:
                    for g in [g for g in guests if g.poll() is not None]:
                        guests.remove(g)
                        failed += g.returncode != 0
                    if len(guests) < 5:
                        visits += 1
                        which = random.randrange(len(recordings))
                        try:
                            there = ["--band", json.load(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/healthz", timeout=5))["radios"][which]["band"]] if which else []
                        except (OSError, ValueError, LookupError):
                            there, which = [], 0
                        more = random.choice(([], ["--decoder", "psk31"], ["--decoder", "morse"], ["--ago", "20"], ["--again", "5"], ["--decoder", "ft8"]))
                        guests.append(subprocess.Popen([client, "--url", f"ws://127.0.0.1:{PORT}/ws", "--freq", str(centers[which] + random.randrange(-140, 140) * 1000), "--mode", random.choice(("usb", "lsb", "cw", "am", "sam")),
                                                        "--out", "/dev/null", "--seconds", str(random.randrange(5, 120)), *there, *more], stdout=subprocess.DEVNULL, stderr=open(folder / "clients.log", "a")))
                    time.sleep(2)
                try:
                    h = json.load(urllib.request.urlopen(f"http://127.0.0.1:{PORT}/healthz", timeout=5))
                except (OSError, ValueError):
                    h = None
                status = dict(line.split(":\t", 1) for line in open(f"/proc/{server.pid}/status") if ":\t" in line)
                row = {"time": time.time(), "ok": bool(h and all(r["trouble"] is None for r in h["radios"])), "busy": max(r["busy"] for r in h["radios"]) if h else 0, "skipped": sum(r["skipped_samples"] for r in h["radios"]) if h else -1, "listeners": h["listeners"] if h else -1,
                       "mb": int(status["VmRSS"].split()[0]) // 1024, "threads": int(status["Threads"]), "files": len(os.listdir(f"/proc/{server.pid}/fd")), "visits": visits, "failed": failed}
                out.write(json.dumps(row) + "\n")
                out.flush()
    finally:
        for g in guests:
            g.kill()
        server.terminate()
        server.wait(20)
    report(folder)


if sys.argv[1] == "report":
    report(pathlib.Path(sys.argv[2]))
else:
    run([pathlib.Path(p).resolve() for p in sys.argv[1].split(",")], pathlib.Path(sys.argv[2]).resolve(), float(sys.argv[3]) if len(sys.argv) > 3 else 24)
