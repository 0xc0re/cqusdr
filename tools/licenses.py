#!/usr/bin/env python3
"""Lists the work of others that is part of cqusdr, with its licenses, in THIRD-PARTY.txt.

    tools/licenses.py            write the list again
    tools/licenses.py --check    fail if it is out of date, or a license is not one we accept

The crates come from Cargo's own metadata, and their texts from the sources Cargo keeps.
"""
import collections, json, os, pathlib, re, subprocess, sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
LIST = ROOT / "THIRD-PARTY.txt"
# Cargo takes turns here; a machine that only checks this has nobody to wait for.
CARGO = ["cargo"] if os.environ.get("CI") else [str(ROOT / "tools/capped.sh"), "cargo"]
# What the program is built for. Others may need a few more crates.
TARGETS = "x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"
# In the order we choose where a crate offers several. AGENTS.md says which are fine.
ACCEPTED = "MIT", "Apache-2.0", "BSD-3-Clause", "BSD-2-Clause", "ISC", "0BSD", "Zlib", "Unicode-3.0", "Unlicense"
TEXTS = re.compile(r"^(licen[cs]e|copying|unlicense|notice)", re.IGNORECASE)

# What is no crate: where it is, what it is, and what its makers ask.
OTHERS = [
    ("web/map-world.bin, web/map-detail.bin, web/land.ts", "Natural Earth, https://www.naturalearthdata.com", "Public domain. Made with tools/map-data.py; docs/map-data.md says from what."),
    ("Maps an owner makes with tools/map-data.py region", "US Census Bureau: TIGER/Line, cartographic boundaries, gazetteer and population estimates of 2023", "Public domain, as works of the US government. Not part of the program."),
    ("web/ramps.ts, Turbo", "Google, https://github.com/google/turbo", "Apache-2.0. A few of its colors."),
    ("web/ramps.ts, Viridis and Inferno", "matplotlib, https://bids.github.io/colormap", "CC0-1.0. A few of their colors."),
    ("crates/etheme", "Follows themey in how it reads settings of Enlightenment e16", "MIT, by an author of cqusdr."),
    ("Themes", "None come with cqusdr. An owner adds .etheme files, which stay under the licenses of their makers", "Not part of the program."),
]


def choose(expression):
    """The licenses we use a crate under, or None if that is none we accept."""
    chosen = []
    for part in re.split(r"\s+AND\s+", expression.replace("/", " OR ")):
        offered = [o.strip(" ()").split(" WITH ")[0] for o in part.split(" OR ")]
        good = [a for a in ACCEPTED if a in offered]
        if not good:
            return None
        chosen.append(good[0])
    return chosen


def crates():
    """Every crate that is built into the program, from its dependencies outward."""
    found = {}
    for target in TARGETS:
        data = json.loads(subprocess.run([*CARGO, "metadata", "--locked", "--format-version", "1", "--filter-platform", target], cwd=ROOT, check=True, capture_output=True).stdout)
        packages, nodes = {p["id"]: p for p in data["packages"]}, {n["id"]: n for n in data["resolve"]["nodes"]}
        waiting, seen = [i for i, p in packages.items() if p["name"] == "cq-server"], set()
        while waiting:
            one = waiting.pop()
            if one in seen:
                continue
            seen.add(one)
            waiting += [d["pkg"] for d in nodes[one]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
        # That has what only tests switch on as well, such as ts-rs. The tree of the program itself hasn't.
        tree = subprocess.run([*CARGO, "tree", "--locked", "--package", "cq-server", "--edges", "normal", "--target", target, "--prefix", "none"], cwd=ROOT, check=True, capture_output=True, text=True).stdout
        built = {tuple(line.split()[:2]) for line in tree.splitlines() if line}
        found |= {i: p for i in seen if (p := packages[i])["source"] and (p["name"], f"v{p['version']}") in built}
    return sorted(found.values(), key=lambda p: (p["name"], p["version"]))


def texts(package, chosen):
    """The license files that belong to our choice, or all where their names don't tell."""
    files = sorted(f for f in pathlib.Path(package["manifest_path"]).parent.iterdir() if f.is_file() and TEXTS.match(f.name))
    short = {"MIT": "mit", "Apache-2.0": "apache", "Unlicense": "unlicense", "Zlib": "zlib", "BSD-3-Clause": "bsd", "BSD-2-Clause": "bsd", "Unicode-3.0": "unicode", "0BSD": "0bsd"}
    told = [f for f in files if any(short.get(c, c) in f.name.lower() for c in chosen)]
    notices = [f for f in files if f.name.lower().startswith("notice")]
    return ["\n".join(line.rstrip() for line in f.read_text("utf-8", "replace").strip().splitlines()) for f in dict.fromkeys((told or files) + notices)]


def tools_of_the_page():
    """What is wrong with the packages that check the types of the page. None of them becomes part of the program."""
    packages = {name.removeprefix("node_modules/"): p for name, p in json.loads((ROOT / "package-lock.json").read_text())["packages"].items() if name}
    return [f"{name} in package-lock.json: {p.get('license')}" for name, p in packages.items() if not choose(p.get("license") or "none")] + [
        f"{name} in package-lock.json: only TypeScript belongs there" for name in packages if name != "typescript" and not name.startswith("@typescript/typescript-")] + [
        f"{name} in package-lock.json: not from registry.npmjs.org with a checksum" for name, p in packages.items()
        if not p.get("resolved", "").startswith("https://registry.npmjs.org/") or not p.get("integrity", "").startswith("sha512-")]


def main():
    bad, rows, shared, silent = tools_of_the_page(), [], collections.OrderedDict(), []
    for p in crates():
        name, chosen = f"{p['name']} {p['version']}", choose(p["license"] or "none")
        if not chosen:
            bad.append(f"{name}: {p['license']}")
            continue
        rows.append(f"{name:<34}{' and '.join(dict.fromkeys(chosen)):<26}{p['repository'] or ''}".rstrip())
        for words in texts(p, chosen):
            shared.setdefault(words, []).append(name)
        if not texts(p, chosen):
            silent.append(name)
    if bad:
        sys.exit("These licenses are not accepted:\n  " + "\n  ".join(bad))
    line = "=" * 78
    out = ["The work of others that is part of cqusdr", "", "Written by tools/licenses.py; do not edit. cqusdr itself is under the MIT license, see",
           "LICENSE. Files in programs/ that say so are under the GPL; they run as programs of", "their own and are not part of the server.", "",
           "Rust's own library, by the Rust project, is part of every Rust program: MIT or Apache-2.0,", "https://github.com/rust-lang/rust.", "", line, "Maps, colors, themes and schedules", line, ""]
    for where, what, terms in (o for o in OTHERS if not o[0].startswith("docs/mockup") or (ROOT / o[0]).exists()):
        out += [where, f"    {what}", f"    {terms}", ""]
    out += [line, f"Crates, {len(rows)} of them, and the license we use each under", line, "", *rows, ""]
    if silent:
        out += ["Without a license text of their own: " + ", ".join(silent) + ".", ""]
    out += [line, "The texts of these licenses", line, ""]
    for words, names in shared.items():
        out += ["For " + ", ".join(names) + ":", "", words, "", "-" * 78, ""]
    new = "\n".join(out)
    if "--check" in sys.argv:
        if not LIST.exists() or LIST.read_text() != new:
            sys.exit("THIRD-PARTY.txt is out of date: run tools/licenses.py")
        return print(f"{len(rows)} crates, all with accepted licenses")
    LIST.write_text(new)
    print(f"{len(rows)} crates written to THIRD-PARTY.txt")


main()
