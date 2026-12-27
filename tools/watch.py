#!/usr/bin/env python3
"""Looks once whether the server answers, the radio sends and the speech recognition
answers, and starts again only what does not. systemd starts it twice a minute and
starts what has ended by itself; this is for what still runs and does nothing.

    watch.py --name cqusdr --server 127.0.0.1:8095 [--speech 127.0.0.1:8178|none]

Something has to fail at two looks in a row, and is left alone while it is only just
starting. What the owner has stopped stays stopped. What it does is in the journal:
journalctl --user --unit cqusdr-watch
"""
import argparse, http.client, json, os, pathlib, subprocess, time

PATIENCE = 10  # seconds for an answer
SILENT = 45  # seconds without a sample
STRIKES = 2
# Seconds after its start in which nobody minds. SDRplay's service takes the longest.
STARTS_IN = {"server": 60, "radio": 90, "speech": 90}
# What was no better after a new start isn't helped by one after the other: a radio that is
# unplugged, or a slow disk on which a start takes longer than is allowed for above.
AGAIN_AFTER = 300


def runs_for(unit):
    """Seconds since it was started, or None if it isn't running."""
    shown = subprocess.run(["systemctl", "--user", "show", unit, "--property", "ActiveState,ActiveEnterTimestampMonotonic"],
                           capture_output=True, text=True, timeout=20).stdout
    now = dict(line.split("=", 1) for line in shown.splitlines() if "=" in line)
    if now.get("ActiveState") != "active":
        return None
    return time.monotonic() - int(now["ActiveEnterTimestampMonotonic"]) / 1e6


def ask(address, path):
    """What it answers, whatever that is, or None. Nothing at all if it hangs up: that is what
    a station does that is full, and strangers can fill it. It is not one that hangs."""
    host, port = address.rsplit(":", 1)
    connection = http.client.HTTPConnection(host.strip("[]"), int(port), timeout=PATIENCE)
    try:
        connection.request("GET", path)
        return connection.getresponse().read(1 << 20)
    except (ConnectionResetError, BrokenPipeError):  # also http.client.RemoteDisconnected
        return b""
    except (OSError, http.client.HTTPException):
        return None
    finally:
        connection.close()


def silence(health):
    """Seconds since the last sample of the radio that has sent one most recently."""
    try:
        return min((float(radio["silent_s"]) for radio in json.loads(health)["radios"]), default=0)
    except (ValueError, KeyError, TypeError):
        return 0  # an answer nobody understands is no reason to touch the radio


class Watch:
    def __init__(self, name):
        self.name = name
        self.notes = pathlib.Path(os.environ["RUNTIME_DIRECTORY"])

    def note(self, what):
        try:
            return int((self.notes / what).read_text())
        except (OSError, ValueError):
            return 0

    def is_well(self, part):
        for what in (part, f"{part}-again"):
            (self.notes / what).unlink(missing_ok=True)

    def failed(self, part, age, why):
        """Once more it did not do its work. `age` says for how long it runs."""
        strikes = self.note(part) + 1
        if strikes >= STRIKES and age >= (AGAIN_AFTER if self.note(f"{part}-again") else 0):
            print(f"{why}; starting it again", flush=True)
            subprocess.run(["systemctl", "--user", "try-restart", "--no-block", f"{self.name}-{part}.service"], check=True, timeout=20)
            (self.notes / f"{part}-again").write_text("1")
            strikes = 0
        (self.notes / part).write_text(str(strikes))

    def settled(self, part):
        """For how long it runs, if it has had the time to start."""
        age = runs_for(f"{self.name}-{part}.service")
        if age is not None and age >= STARTS_IN[part]:
            return age
        (self.notes / part).unlink(missing_ok=True)
        return None


def main():
    options = argparse.ArgumentParser()
    options.add_argument("--name", required=True)
    options.add_argument("--server", required=True)
    options.add_argument("--speech", default="none")
    options = options.parse_args()
    watch = Watch(options.name)

    if options.speech != "none" and (age := watch.settled("speech")):
        if ask(options.speech, "/") is None:
            watch.failed("speech", age, "the speech recognition did not answer")
        else:
            watch.is_well("speech")

    if not (age := watch.settled("server")):
        return
    health = ask(options.server, "/healthz")
    if health is None:
        # How the radio is nobody knows now, so its looks aren't in a row.
        (watch.notes / "radio").unlink(missing_ok=True)
        return watch.failed("server", age, "the server did not answer")
    watch.is_well("server")
    if not health:
        return
    silent = silence(health)
    if silent <= SILENT:
        watch.is_well("radio")
    elif age := watch.settled("radio"):
        watch.failed("radio", age, f"no samples for {silent:.0f} seconds from the radio program")


main()
