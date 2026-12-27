#!/usr/bin/env python3
"""Makes the list of which addresses belong to which country, for letting visitors
in by country. Only for whoever runs the station: run it yourself, and give the
file it makes to your station under Settings, Listeners, Robots and countries.

    tools/countries.py countries.bin             fetches what the five registries
                                                 publish, about 40 MB, and packs it
    tools/countries.py countries.bin FILE ...    packs files you have already

The files are the "delegated extended" statistics of AFRINIC, APNIC, ARIN, LACNIC
and the RIPE NCC. They say in which country an address was registered, which is not
always where it is used. Addresses move, so make a new list now and then. Needs
nothing but Python. crates/server/src/countries.rs describes the result.
"""
import ipaddress, itertools, os, re, struct, sys, urllib.request

SOURCES = [
    "https://ftp.afrinic.net/pub/stats/afrinic/delegated-afrinic-extended-latest",
    "https://ftp.apnic.net/stats/apnic/delegated-apnic-extended-latest",
    "https://ftp.arin.net/pub/stats/arin/delegated-arin-extended-latest",
    "https://ftp.lacnic.net/pub/stats/lacnic/delegated-lacnic-extended-latest",
    "https://ftp.ripe.net/pub/stats/ripencc/delegated-ripencc-extended-latest",
]
BIGGEST = 100 << 20


def fetch(address):
    print(f"fetching {address}", file=sys.stderr)
    with urllib.request.urlopen(address, timeout=60) as reply:
        text = reply.read(BIGGEST + 1)
    if len(text) > BIGGEST:
        sys.exit(f"{address} is far too big to be right")
    return text


def read(text, name):
    """The day of the data, and (start, end, country) of the IPv4 and of the IPv6 ranges."""
    day, ranges = 0, {"ipv4": [], "ipv6": []}
    lines, promised = dict.fromkeys(ranges, 0), dict.fromkeys(ranges, 0)
    for line in text.decode("ascii", "replace").splitlines():
        parts = line.strip().split("|")
        if len(parts) >= 6 and parts[0].replace(".", "").isdigit() and re.fullmatch("[12][0-9]{7}", parts[5]):
            day = max(day, int(parts[5]))
            continue
        if len(parts) >= 6 and parts[2] in ranges:
            if parts[5] == "summary":
                promised[parts[2]] = int(parts[4]) if re.fullmatch("[0-9]{1,8}", parts[4]) else 0
                continue
            lines[parts[2]] += 1
        if len(parts) < 7 or parts[2] not in ranges or parts[6] not in ("allocated", "assigned"):
            continue
        country, kind, start, size = parts[1].upper(), parts[2], parts[3], parts[4]
        if not (len(country) == 2 and country.isascii() and country.isalpha()) or country == "ZZ":
            continue
        try:
            if kind == "ipv4":
                first = int(ipaddress.IPv4Address(start))
                end = min(first + int(size), 1 << 32)
            else:
                # Nobody is given less than the first half of an address.
                first, bits = int(ipaddress.IPv6Address(start)) >> 64, int(size)
                end = first + (1 << 64 - bits) if 0 < bits <= 64 else first
        except ValueError:
            continue
        if end > first:
            ranges[kind].append((first, end, country))
    if not ranges["ipv4"] and not ranges["ipv6"]:
        sys.exit(f"there are no addresses in {name}; nothing was written")
    # The file says itself how many there are. When a download breaks off, the last are missing.
    if any(lines[kind] < promised[kind] * 0.99 for kind in ranges):
        sys.exit(f"{name} is not complete; nothing was written. Try again")
    return day, ranges["ipv4"], ranges["ipv6"]


def pack(ranges, most):
    """Where each country begins, in order. Two zeros say that nobody knows."""
    out, at = [], 0
    def begin(where, country):
        if out and out[-1][0] == where:
            out.pop()
        if (out[-1][1] if out else b"\0\0") != country:
            out.append((where, country))
    for first, end, country in sorted(ranges):
        first = max(first, at)  # what two registries claim stays with the first
        if end <= first:
            continue
        if first > at:
            begin(at, b"\0\0")
        begin(first, country.encode())
        at = end
    if at < most:
        begin(at, b"\0\0")
    return out


def main(target, files):
    texts = [(open(f, "rb").read(), f) for f in files] or [(fetch(s), s) for s in SOURCES]
    days, v4, v6 = zip(*(read(text, name) for text, name in texts))
    v4, v6 = pack(itertools.chain(*v4), 1 << 32), pack(itertools.chain(*v6), 1 << 64)
    body = struct.pack("<4sIII", b"CQC1", max(days), len(v4), len(v6))
    for entries, kind in ((v4, "I"), (v6, "Q")):
        body += struct.pack(f"<{len(entries)}{kind}", *(start for start, _ in entries)) + b"".join(c for _, c in entries)
    with open(target + ".new", "wb") as out:
        out.write(body)
    os.replace(target + ".new", target)
    print(f"{target}: {len(v4)} parts of IPv4 and {len(v6)} of IPv6 from {len({c for _, c in v4 + v6} - {bytes(2)})} countries, {len(body) / 1e6:.1f} MB")


if __name__ == "__main__":
    if len(sys.argv) < 2 or sys.argv[1].startswith("-"):
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2:])
