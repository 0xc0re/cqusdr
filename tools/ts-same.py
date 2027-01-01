#!/usr/bin/env python3
"""Proves that a module of the page became TypeScript and nothing else.

    tools/ts-same.py REF [web/NAME.ts ...]

REF is a commit, such as HEAD or main. For each .ts, or only for those named, it takes the script as the browser would
get it now, made by the same build as the program, and compares it with web/NAME.js, or NAME.ts without its types, at
REF. White space, comments, a comma at the end of a list and a `;` too many make no difference. Where a line ends does
if JavaScript puts a `;` there by itself. It ends with 0 if nothing else differs, and otherwise with 1, says where, and
what stood there. It needs Node; tools/node.sh says what to do if it is missing.
"""
import pathlib, subprocess, sys, tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent


def git(*command):
    return subprocess.run(["git", "-C", str(ROOT), *command], check=True, capture_output=True).stdout


def main(ref, *names):
    try:
        ref = git("rev-parse", "--verify", "--quiet", f"{ref}^{{commit}}").decode().strip()
    except subprocess.CalledProcessError:
        sys.exit(f"FAIL there is no commit {ref}")
    before = {pathlib.PurePath(name).name for name in git("ls-tree", "--name-only", ref, "web/").decode().splitlines()}
    now = {f.name for f in (ROOT / "web").iterdir() if f.suffix in (".ts", ".js")}
    asked = {pathlib.PurePath(name).name for name in names} or {name for name in now if name.endswith(".ts")}
    if unknown := sorted(name for name in asked if name not in now or not name.endswith(".ts")):
        sys.exit(f"FAIL there is no web/{', web/'.join(unknown)}, or it is not TypeScript")
    made = subprocess.run([str(ROOT / "tools/page.sh")], stdout=subprocess.PIPE, text=True)
    if made.returncode:
        sys.exit(1)
    page, pairs, new = pathlib.Path(made.stdout.strip()), [], []
    with tempfile.TemporaryDirectory() as folder:
        for name in sorted(asked):
            stem = name.removesuffix(".ts")
            old = next((old for old in (f"{stem}.js", name) if old in before), None)
            if not old:
                new.append(name)
                continue
            (pathlib.Path(folder) / old).write_bytes(git("show", f"{ref}:web/{old}"))
            pairs += [f"{folder}/{old}", str(page / f"{stem}.js"), f"web/{name}"]
        good = not pairs or not subprocess.run([str(ROOT / "tools/node.sh"), "tools/types.js", "same", *pairs]).returncode
    # A script that vanished has no .ts that would tell.
    gone = [] if names else sorted(old for old in before if old.endswith((".js", ".ts")) and not {old, old[:-3] + ".ts", old[:-3] + ".js"} & now)
    for old in gone:
        print(f"web/{old}: is gone")
    for name in new:
        print(f"web/{name}: is new since then, so there is nothing to compare")
    if not good or gone:
        print(f"FAIL not the same as at {ref[:9]}")
        return 1
    print(f"{len(pairs) // 3} scripts do the same as at {ref[:9]}")
    return 0


if __name__ == "__main__":
    if len(sys.argv) < 2 or sys.argv[1].startswith("-"):
        sys.exit(__doc__.strip())
    sys.exit(main(*sys.argv[1:]))
