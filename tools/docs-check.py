#!/usr/bin/env python3
"""Fails when the documents and the source part.

    tools/docs-check.py [ROOT]

It compares the links of all documents with the files and headings, the options of the server with the guides, the
finer limits with their table, the three lists of page checks with each other, and the decoders with parity.md.
"""
import os, pathlib, re, stat, subprocess, sys, unicodedata, urllib.parse

GUIDES = "docs/install.md", "docs/bands-and-radios.md"
ARGS = "crates/server/src/args.rs"
CONFIG = "crates/server/src/default-config.toml"
RUNNER, WORKFLOW, DEVELOPMENT = "tools/page-check.sh", ".github/workflows/check.yml", "docs/development.md"
LIBRARY, OUTSIDE, PARITY = "crates/decoders/src/lib.rs", "crates/decoders/src/outside/mod.rs", "docs/parity.md"
# What parity.md calls a decoder where that is not its name in the registry.
CALLED = {
    "cwskim": "CW Skimmer", "rttyskim": "RTTY Skimmer", "pskskim": "PSK31 and PSK63 Skimmer",
    "psk63skim": "PSK31 and PSK63 Skimmer", "morse": "CW decoder", "rds": "station names", "ais": "AIS",
    "captions": "Speech Transcriber", "tones": "SelCall", "alerts": "EAS", "ism": "ISM sensors",
    "wmbus": "Wireless M-Bus", "js8": "JS8Call", "rs41": "RS41", "dfm": "DFM9", "mts01": "MTS01", "m10": "M10", "m20": "M20",
    **{f"contestia{size}": "Contestia" for size in ("8_250", "8_500", "16_500", "16_1000", "32_1000")},
}


def fail(file, line, what):
    return f"FAIL {file}:{line} {what}"


def read(root, name):
    """The text of a file, or nothing if it is not there."""
    try:
        return (pathlib.Path(root) / name).read_text(encoding="utf-8", errors="replace")
    except OSError:
        return ""


def missing(root, *names):
    return [fail(name, 1, "is not there") for name in names if not (pathlib.Path(root) / name).is_file()]


def line_of(text, position):
    return text.count("\n", 0, position) + 1


def whole(word):
    """A pattern for a word that is not part of a longer one."""
    return rf"(?<![\w-]){re.escape(word)}(?![\w-])"


# Links

def there(path):
    """Whether there is a file, or something that can't be told from one. Only what is really gone is not."""
    try:
        return not stat.S_ISDIR(os.lstat(path).st_mode)
    except (FileNotFoundError, NotADirectoryError):
        return False
    except OSError:
        return True


def tracked(root, wrong):
    """The files git knows, or all files where there is no repository. Folders that can't be read go into wrong."""
    root = pathlib.Path(root)

    def unread(error):
        wrong.append(fail(os.path.relpath(error.filename, root), 1, f"couldn't be read: {error.strerror}"))

    if (root / ".git").exists():
        listed = subprocess.run(["git", "-C", str(root), "ls-files", "-z"], capture_output=True, text=True, check=True)
        return [name for name in listed.stdout.split("\0") if name and there(root / name)]
    return [
        os.path.relpath(os.path.join(folder, name), root)
        for folder, folders, names in os.walk(root, onerror=unread)
        if not folders.__setitem__(slice(None), [f for f in folders if f not in (".git", "target")])
        for name in names
    ]


def prose(text):
    """The lines that are not in a code block, with their numbers."""
    fence, code, blank, lists = None, False, True, []
    for number, line in enumerate(text.splitlines(), 1):
        line = re.sub(r"^(\s{0,3}>\s?)+", "", line.expandtabs(4))
        if fence:
            if re.fullmatch(rf"\s*{fence[0]}{{{len(fence)},}}\s*", line):
                fence = None
            continue
        if not line.strip():
            blank = True
            continue
        indent = len(line) - len(line.lstrip())
        if blank or code:
            while lists and indent < lists[-1]:
                lists.pop()
            # Four columns further in than the text around it, after an empty line.
            code = indent >= (lists[-1] if lists else 0) + 4
        blank = False
        if code:
            continue
        item = re.match(r"(\s*)([-*+]|\d{1,9}[.)])\s+", line)
        if item:
            while lists and indent < lists[-1]:
                lists.pop()
            lists.append(len(item[0]))
        opens = re.match(r"\s*(?:(?:[-*+]|\d{1,9}[.)])\s+)?(`{3,}(?=[^`]*$)|~{3,})", line)
        if opens:
            fence = opens[1]
            continue
        yield number, line


def document(root, name):
    """The text of a document, and why it can't be read."""
    try:
        return (pathlib.Path(root) / name).read_text(encoding="utf-8"), None
    except UnicodeDecodeError:
        return "", "is not UTF-8"
    except OSError as error:
        return "", f"couldn't be read: {error.strerror}"


CODE = re.compile(r"(?<!`)(`+)(?!`)(.+?)(?<!`)\1(?!`)")


def slug(heading):
    """The anchor GitHub gives a heading."""
    heading = re.sub(r"\s+#+\s*$", "", heading).strip()
    parts, last = [], 0
    for span in [*CODE.finditer(heading), None]:
        plain = heading[last : span.start() if span else len(heading)]
        plain = re.sub(r"!?\[([^\]]*)\](\([^)]*\)|\[[^\]]*\])", r"\1", plain)
        plain = re.sub(r"</?[A-Za-z][^>]*>", "", plain)
        parts.append(re.sub(r"(?<!\w)_+|_+(?!\w)", "", plain))
        if span:
            parts.append(span[2])
            last = span.end()
    kept = (c for c in "".join(parts).lower() if c in " -" or unicodedata.category(c)[0] in "LMN" or unicodedata.category(c) == "Pc")
    return "".join(kept).replace(" ", "-")


def anchors(text):
    found = set()
    for _, line in prose(text):
        heading = re.match(r"\s{0,3}#{1,6}\s+(.*)", line)
        if heading:
            own = slug(heading[1])
            name, n = own, 0
            while name in found:
                n += 1
                name = f"{own}-{n}"
            found.add(name)
        found.update(re.findall(r"""<a\s[^>]*(?:name|id)=["']([^"']+)""", line))
    return found


def without_code(line):
    """The line with each piece of code as one word, which is another for other code."""
    return CODE.sub(lambda code: "code" + code[2].encode().hex(), line)


DEFINITION = re.compile(r"\s{0,3}\[([^\]^][^\]]*)\]:\s*(<[^>]*>|\S+)")
TITLE = r"""(?:\s+(?:"[^"]*"|'[^']*'|\([^()]*\)))?"""


def targets(line):
    line = without_code(line)
    for found in re.finditer(rf"""\]\(\s*(<[^>]*>|[^()\s]*(?:\([^()\s]*\)[^()\s]*)*){TITLE}\s*\)""", line):
        yield found[1].strip("<>")
    definition = DEFINITION.match(line)
    if definition:
        yield definition[2].strip("<>")
    yield from re.findall(r"""<(?:a|img)\s[^>]*?(?:href|src)=["']([^"']+)""", line)


def label(text):
    return " ".join(text.split()).casefold()


def undefined(text):
    """Names of links, such as [this][name], that no line of the document defines."""
    lines = [(number, without_code(line)) for number, line in prose(text)]
    defined = {label(found[1]) for _, line in lines if (found := DEFINITION.match(line))}
    for number, line in lines:
        for found in re.finditer(r"\[([^\[\]]*)\]\[([^\[\]^][^\[\]]*)?\]|\]\[([^\[\]^][^\[\]]*)\]", line):
            name = found[2] or found[3] or found[1]
            if name.strip() and not (found[1] or "").startswith("^") and label(name) not in defined:
                yield number, name


def links(root):
    found = []
    files = set(tracked(root, found))
    folders = {"."} | {str(parent) for name in files for parent in pathlib.PurePosixPath(name).parents}
    documents = sorted(f for f in files if f.endswith(".md"))
    if not documents:
        found.append(fail(".", 1, "has no document that could be read"))
    for name in documents:
        text, wrong = document(root, name)
        if wrong:
            found.append(fail(name, 1, wrong))
        found += [fail(name, number, f"links to [{to}], which it defines nowhere") for number, to in undefined(text)]
        for number, line in prose(text):
            for target in targets(line):
                # Help opens pages of the app with settings:, which leads nowhere in any other document.
                if target.startswith("settings:"):
                    if not name.startswith("web/help/"):
                        found.append(fail(name, number, f"links to {target}, which only works in web/help"))
                    continue
                if re.match(r"[A-Za-z][A-Za-z0-9+.-]*:|//", target):
                    continue
                path, _, anchor = target.partition("#")
                path = urllib.parse.unquote(path)
                if path:
                    base = "" if path.startswith("/") else os.path.dirname(name)
                    leads = os.path.normpath(os.path.join(base, path.lstrip("/")))
                else:
                    leads = name
                if leads not in files and leads not in folders:
                    found.append(fail(name, number, f"links to {target}, and there is no {leads}"))
                elif anchor and leads.endswith(".md") and urllib.parse.unquote(anchor) not in anchors(read(root, leads)):
                    found.append(fail(name, number, f"links to {target}, and {leads} has no such heading"))
    return found


# Options of the server

def flags(root):
    if gone := missing(root, ARGS):
        return gone
    source = read(root, ARGS).split("#[cfg(test)]")[0]
    guides = "\n".join(read(root, name) for name in GUIDES)
    first = {}
    for flag in re.finditer(r'"(--[a-z0-9][a-z0-9-]*)"', source):
        first.setdefault(flag[1], line_of(source, flag.start()))
    if not first:
        return [fail(ARGS, 1, "no option could be read from it")]
    # Some do their work elsewhere and are only named in the text that --help shows.
    told = re.search(r'const HELP: &str = "(.*?)(?<!\\)";', source, re.S)
    if not told:
        return [fail(ARGS, 1, "the text of --help could not be read from it")]
    for flag in re.finditer(r"(?<![\w-])--[a-z0-9][a-z0-9-]*", told[1]):
        first.setdefault(flag[0], line_of(source, told.start(1) + flag.start()))
    return [
        fail(ARGS, line, f"{flag} is named in neither {GUIDES[0]} nor {GUIDES[1]}")
        for flag, line in first.items()
        if not re.search(whole(flag), guides)
    ]


# The finer limits

def section(text, heading):
    """What stands under a heading, and the number of its first line."""
    start = re.search(rf"^{re.escape(heading)}\s*$", text, re.M)
    if not start:
        return "", 1
    rest = text[start.end() :]
    end = re.search(r"^#{1,6} ", rest, re.M)
    return rest[: end.start() if end else len(rest)], line_of(text, start.start())


def limits(root):
    if gone := missing(root, CONFIG, GUIDES[0]):
        return gone
    usual, inside = {}, False
    for number, line in enumerate(read(root, CONFIG).splitlines(), 1):
        if line.startswith("["):
            inside = line.strip() == "[limits]"
        elif inside and (setting := re.match(r"(\w+)\s*=\s*([^#]+)", line)):
            usual[setting[1]] = setting[2].strip(), number
    table, start = section(read(root, GUIDES[0]), "### The finer limits")
    told, found = {}, []
    for offset, line in enumerate(table.split("\n")):
        row = re.match(r"\|((?:\s*`\w+`,?)+)\s*\|([^|]*)\|", line)
        if not row:
            continue
        names, values = re.findall(r"`(\w+)`", row[1]), [v.strip() for v in row[2].split(",")]
        if len(names) != len(values):
            found.append(fail(GUIDES[0], start + offset, f"{len(names)} limits and {len(values)} values in one row"))
        told.update({name: (value, start + offset) for name, value in zip(names, values)})
    if not usual:
        found.append(fail(CONFIG, 1, "no limit could be read from [limits]"))
    for name, (value, line) in usual.items():
        if name not in told:
            found.append(fail(CONFIG, line, f"{name} is not in the table of finer limits in {GUIDES[0]}"))
        elif told[name][0] != value:
            found.append(fail(GUIDES[0], told[name][1], f"{name} is {told[name][0]} here and {value} in {CONFIG}"))
    found += [fail(GUIDES[0], line, f"{name} is not in [limits] of {CONFIG}") for name, (_, line) in told.items() if name not in usual]
    return found


# The page checks

def page_checks(root):
    if gone := missing(root, RUNNER, WORKFLOW, DEVELOPMENT):
        return gone
    lists = {}
    for file, pattern in ((RUNNER, r"^parts=\(([^)]*)\)"), (WORKFLOW, r"^\s*part:\s*\[([^\]]*)\]")):
        text = read(root, file)
        given = re.search(pattern, text, re.M)
        lists[file] = (set(re.findall(r"\w+", given[1])), line_of(text, given.start(1))) if given else (set(), 1)
    table, start = section(read(root, DEVELOPMENT), "### The page checks")
    lists[DEVELOPMENT] = set(re.findall(r"^\| `(\w+)` \|", table, re.M)), start
    found = [fail(file, line, "no list of page checks could be read") for file, (names, line) in lists.items() if not names]
    for name in sorted(set().union(*(names for names, _ in lists.values()))):
        with_it = " and ".join(file for file, (names, _) in lists.items() if name in names)
        found += [
            fail(file, line, f"{name} is missing from this list of page checks; it is in {with_it}")
            for file, (names, line) in lists.items()
            if names and name not in names
        ]
    return found


# Decoders

def registry(root):
    """(id, name, file, line) of every decoder, and what could not be read."""
    found, wrong = [], []
    for file, one, count in (
        (LIBRARY, r'static\s+\w+\s*:\s*DecoderInfo\s*=\s*(?:\w+\(|DecoderInfo\s*\{\s*id:)\s*"(\w+)",\s*(?:name:\s*)?"([^"]*)"', r"static\s+OWN\s*:\s*\[&DecoderInfo;\s*(\d+)\]"),
        (OUTSIDE, r'info:\s*info\(\s*"(\w+)",\s*"([^"]*)"', r"static\s+ALL\s*:\s*\[Outside;\s*(\d+)\]"),
    ):
        source = read(root, file)
        here = [(d[1], d[2], file, line_of(source, d.start(1))) for d in re.finditer(one, source)]
        said = re.search(count, source)
        if not said or int(said[1]) != len(here):
            wrong.append(fail(file, line_of(source, said.start()) if said else 1, f"read {len(here)} decoders, but the list says {said[1] if said else 'no number'}"))
        found += here
    return found, wrong


def named(name, heads):
    """Whether a name is in one of the headings, also in a row of them such as "Throb 1, 2 and 4"."""
    row = re.fullmatch(r"(.*?)([ -]?)(\d[\d/]*)", name)
    for head in heads:
        if re.search(rf"(?<!\w){re.escape(name)}(?!\w)", head, re.I):
            return True
        if row:
            family, between, number = row.groups()
            for numbers in re.findall(rf"(?<!\w){re.escape(family + between)}(\d[\d/]*(?:(?:, | and )\d[\d/]*(?![\w/]))*)", head, re.I):
                if number in re.split(r", | and ", numbers):
                    return True
    return False


def decoders(root):
    if gone := missing(root, LIBRARY, OUTSIDE, PARITY):
        return gone
    # Only what an item is about counts, not what its proof mentions.
    heads = [re.split(r"\): ", item, maxsplit=1)[0] if "): " in item else item.split(":")[0]
             for item in re.findall(r"^- \[[ x]\] (.*)", read(root, PARITY), re.M)]
    all_of_them, found = registry(root)
    return found + [
        fail(file, line, f'the decoder "{name}" has no item in {PARITY}')
        for key, name, file, line in all_of_them
        if not named(CALLED.get(key, name), heads)
    ]


def main():
    root = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else pathlib.Path(__file__).resolve().parent.parent)
    found = [line for check in (links, flags, limits, page_checks, decoders) for line in check(root)]
    for line in found:
        print(line)
    sys.exit(1 if found else 0)


if __name__ == "__main__":
    main()
