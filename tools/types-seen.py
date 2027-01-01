#!/usr/bin/env python3
"""Holds web/protocol-types.ts against what the server says and takes in its tests, and the stand-in of the page checks against that.

    CQ_SEEN=/tmp/seen.txt tools/capped.sh cargo test -p cq-server
    tools/types-seen.py /tmp/seen.txt

    CQ_SEEN=/tmp/page.txt tools/page-check.sh
    tools/types-seen.py /tmp/page.txt

It takes several files, too. The first pair shows whether the types are true, the second whether the made-up station
(web/tests/standin.py) and what the page sends to it still are like the real ones. tools/ship.sh does both.

Each different message becomes a constant of its type, and TypeScript has to accept all of them: one
that has a field the type doesn't know, lacks one, or has null where the type has none, fails. It also
names the kinds of messages and the routes that no test has shown. tsc is that of `npm ci`, or the
one in TSC.
"""
import collections, json, os, pathlib, re, shutil, subprocess, sys, tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
TYPES = ROOT / "web/protocol-types.ts"
OPTIONS = {"noEmit": True, "strict": True, "exactOptionalPropertyTypes": True, "noUncheckedIndexedAccess": True, "target": "esnext",
           "module": "esnext", "moduleResolution": "bundler", "allowImportingTsExtensions": True, "types": []}
# Files, and what only a visitor's browser gets.
UNTYPED = re.compile(r"/api/(backup|sound\.wav|gallery/\d)")


def shape(v):
    """Two messages of one shape say the same about a type. Short words may be one of a few, so they count."""
    if isinstance(v, dict):
        return "{" + ",".join(f"{k}:{shape(v[k])}" for k in sorted(v)) + "}"
    if isinstance(v, list):
        return "[" + ",".join(sorted({shape(x) for x in v})) + "]"
    if isinstance(v, str):
        return repr(v) if re.fullmatch(r"[a-z0-9_]{1,16}", v) else "s"
    return "n" if isinstance(v, (int, float)) and not isinstance(v, bool) else repr(v)


def main(*paths):
    # tools/node.sh finds Node and says what to do if it or TypeScript is missing.
    tsc = [os.environ["TSC"]] if os.environ.get("TSC") else [str(ROOT / "tools/node.sh"), str(ROOT / "node_modules/typescript/bin/tsc")]
    # A file that is read may be JSON, too, but the types say nothing of what is in it.
    files = {f"Api['{route}']['body']" for route in
             re.findall(r"^  '([A-Z]+ /api/[^']*)': \{ body: Upload;", TYPES.read_text(encoding="utf-8"), re.M)}
    # The page changes only parts of these.
    files |= {f"Api['PUT /api/{what}']['{which}']" for what in ("station", "door") for which in ("body", "answer")}
    seen = {}
    for line in (line for path in paths for line in open(path, encoding="utf-8")):
        what, _, text = line.rstrip("\n").partition("\t")
        if text and what not in files and not UNTYPED.search(what):
            value = json.loads(text)
            seen.setdefault((what, shape(value)), value)
    if not seen:
        sys.exit(f"{', '.join(paths)}: nothing in there. Were the tests run with CQ_SEEN?")
    names = [f"{what} “{value['type']}”" if what in ("ServerMsg", "ClientMsg") else what for (what, _), value in seen.items()]
    with tempfile.TemporaryDirectory() as folder:
        file, config = pathlib.Path(folder, "seen.ts"), pathlib.Path(folder, "tsconfig.json")
        config.write_text(json.dumps({"compilerOptions": OPTIONS, "files": [file.name]}), encoding="utf-8")
        lines = [f"import type {{ Api, ClientMsg, ServerMsg }} from './{TYPES.name}';"]
        lines += [f"export const m{i}: {what} = {json.dumps(value)};" for i, ((what, _), value) in enumerate(seen.items())]
        file.write_text("\n".join(lines) + "\n", encoding="utf-8")
        shutil.copy(TYPES, folder)
        done = subprocess.run([*tsc, "--project", folder, "--pretty", "false"], capture_output=True, text=True)
    wrong = done.stdout + done.stderr
    said = collections.Counter()
    for line in wrong.splitlines():
        at = re.search(r"seen\.ts\((\d+),\d+\): (.*)", line)
        said[f"{names[int(at[1]) - 2]}: {at[2]}" if at and int(at[1]) > 1 else line] += 1
    for line, times in said.items():
        print(line + (f" ({times} times)" if times > 1 else ""))
    types = TYPES.read_text(encoding="utf-8")
    kinds = {f"{what} {t}" for what in ("ServerMsg", "ClientMsg")
             for t in re.findall(r'"?type"?: "(\w+)"', re.search(rf"export type {what} =(.*?)\n\n", types + "\n\n", re.S)[1])}
    kinds |= {f"Api['{route}']['answer']" for route, answer in
              re.findall(r"^  '([A-Z]+ /api/[^']*)': \{ body: .*; answer: (.*) \};$", types, re.M) if answer != "null"}
    shown = {f"{what} {value['type']}" if what in ("ServerMsg", "ClientMsg") else what for (what, _), value in seen.items()}
    print(f"{len(seen)} different messages held against their types.")
    if missing := sorted(kinds - shown):
        print("In no test: " + ", ".join(missing))
    return done.returncode


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    sys.exit(main(*sys.argv[1:]))
