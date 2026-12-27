#!/usr/bin/env python3
"""Makes up what the five registries publish, as many lines and as untidy as the real
files, for testing tools/countries.py and the server without fetching anything.

    made-registries.py FOLDER [SHARE]

Writes one file for each registry and `truth`: lines of a first address, a last one
and the country both must be found in, or `-`. The format is the one the registries
describe as "extended delegation statistics", version 2. Who has what is invented.
"""
import ipaddress, pathlib, random, sys

folder, share = pathlib.Path(sys.argv[1]), float(sys.argv[2]) if len(sys.argv) > 2 else 1.0
dice = random.Random(1)
# About as many lines of each kind as there are.
SIZES = {"afrinic": (7_000, 3_000, 2_500), "apnic": (60_000, 60_000, 27_000), "arin": (80_000, 60_000, 33_000),
         "lacnic": (25_000, 35_000, 15_000), "ripencc": (100_000, 45_000, 40_000)}
LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXY"
COUNTRIES = {name: [dice.choice(LETTERS) + dice.choice(LETTERS) for _ in range(50)] for name in SIZES}
lines = {name: {"asn": [], "ipv4": [], "ipv6": []} for name in SIZES}
truth = []


def record(name, country, kind, start, size, status):
    end = "" if status in ("available", "reserved") and dice.random() < .5 else f"{dice.getrandbits(64):016x}"
    day = "" if status == "available" else f"{dice.randint(1984, 2025)}{dice.randint(1, 12):02}{dice.randint(1, 28):02}"
    lines[name][kind].append("|".join((name, country, kind, str(start), str(size), day, status, *([end] if end else []))))


def lay_out(kind, first, last, write, sizes):
    """Go through the addresses from one end to the other, so that it is known who has what."""
    left = [name for name in SIZES for _ in range(int(SIZES[name][kind == "ipv6"] * share))]
    dice.shuffle(left)
    typical, at = (last - first) // max(1, len(left)), first
    while left and at < last:
        name = left.pop()
        size = min(sizes(typical), last - at)
        if kind == "ipv6" and at % size:
            # Such blocks begin at whole numbers of their own size.
            truth.append((kind, at, at + size - at % size, None))
            at += size - at % size
        country, what = dice.choice(COUNTRIES[name]), dice.random()
        if what < .08:
            # Nobody's yet. Some registries leave the country out, others write ZZ.
            write(name, dice.choice(("", "ZZ")), at, size, dice.choice(("available", "reserved")))
            truth.append((kind, at, at + size, None))
        elif what < .11:
            truth.append((kind, at, at + size, None))  # in no file at all
        else:
            write(name, country, at, size, dice.choice(("allocated", "assigned")))
            truth.append((kind, at, at + size, country))
            # Moved from one registry to another, and for a day both have it, or a part.
            if what > .98 and size > 1:
                other = dice.choice([n for n in SIZES if n != name])
                inside = size // 2
                write(other, dice.choice(COUNTRIES[other]), at + inside, size - inside, "allocated")
            # Or the second begins in the first and reaches beyond.
            elif what > .96 and size > 1 and at + 2 * size < last:
                other, theirs = dice.choice(list(SIZES)), dice.choice(COUNTRIES[name])
                write(other, theirs, at + size // 2, size, "assigned")
                truth.append((kind, at + size, at + size // 2 + size, theirs))
                at += size // 2
        at += size


def ipv4(name, country, at, size, status):
    record(name, country, "ipv4", ipaddress.IPv4Address(at), size, status)


def ipv6(name, country, at, size, status):
    """Only whole blocks have a line, so half of one may take several. Counted in networks of 64 bits."""
    while size:
        block = min(at & -at, 1 << size.bit_length() - 1)
        record(name, country, "ipv6", ipaddress.IPv6Address(at << 64), 65 - block.bit_length(), status)
        at, size = at + block, size - block


# Mostly powers of two, but not all of them are.
lay_out("ipv4", 1 << 24, 224 << 24, ipv4, lambda typical: 1 << dice.randint(8, max(9, typical.bit_length() + 1)) if dice.random() < .9 else 256 * dice.randint(1, 60))
lay_out("ipv6", 0x2001_0200 << 32, 0x2D00_0000 << 32, ipv6, lambda typical: 1 << dice.choice((16, 16, 16, 28, 32, 32, 32, 32, 35)))
number = 1
for name, (_, _, count) in SIZES.items():
    for _ in range(int(count * share)):
        record(name, dice.choice(COUNTRIES[name]), "asn", number, dice.choice((1, 1, 1, 2, 8)), "allocated")
        number += 8

JUNK = ["", "   ", "#", "# a remark | with | bars | in | it | and | more", "<html><body>503</body></html>", "|||||||", "\x00\xff\xfe" * 9,
        "{0}|FR|ipv4|1.2.3|256|20200101|allocated|x", "{0}|FR|ipv4|300.1.2.3|256|20200101|allocated|x", "{0}|FR|ipv4|9.9.9.0|-256|20200101|allocated|x",
        "{0}|FR|ipv4|9.9.9.0|0|20200101|allocated|x", "{0}|FR|ipv4|9.9.9.0|many|20200101|allocated|x", "{0}|FR|ipv4|9.9.9.0|" + "9" * 5000 + "x|20200101|allocated",
        "{0}|FRA|ipv4|9.9.9.0|256|20200101|allocated|x", "{0}|F1|ipv4|9.9.9.0|256|20200101|allocated|x", "{0}|\u00c9\u00c9|ipv4|9.9.9.0|256|20200101|allocated|x",
        "{0}|FR|ipv6|2001:200::|129|20200101|allocated|x", "{0}|FR|ipv6|2001:200::|0|20200101|allocated|x", "{0}|FR|ipv6|2001:200::|-1|20200101|allocated|x",
        "{0}|FR|ipv6|2001:::200|32|20200101|allocated|x", "{0}|FR|ipv5|9.9.9.0|256|20200101|allocated|x", "{0}|FR|ipv4", "2|{0}|x|x|x|99999999999999999999|+0000"]
for name, kinds in lines.items():
    every = sum(map(len, kinds.values()))
    out = [f"2|{name}|20260130|{every}|19830705|{20260128 + len(name) % 4}|+0100"]
    out += [f"{name}|*|{kind}|*|{len(all)}|summary" for kind, all in kinds.items()]
    for all in kinds.values():
        dice.shuffle(all)  # RIPE's are in order, but nobody promises that
        out += all
    for junk in JUNK:
        out.insert(dice.randint(4, len(out)), junk.format(name))
    # One of them ends its lines as Windows does.
    (folder / f"delegated-{name}-extended").write_bytes(("\r\n" if name == "lacnic" else "\n").join(out).encode() + b"\n")

with open(folder / "truth", "w") as file:
    for kind, first, end, country in truth:
        if kind == "ipv4":
            first, last = ipaddress.IPv4Address(first), ipaddress.IPv4Address(end - 1)
        else:
            first, last = ipaddress.IPv6Address(first << 64), ipaddress.IPv6Address((end << 64) - 1)
        print(first, last, country or "-", file=file)
