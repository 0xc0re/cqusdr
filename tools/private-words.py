#!/usr/bin/env python3
"""Looks for private words in a folder before its files become public.

    tools/private-words.py [--allowed FILE] [--name NAME] [--email ADDRESS] WORDS DIR

WORDS holds one pattern a line, as grep -iE reads them. It ends with 0 only if every file was read in full and nothing
was found; otherwise with 1, and says where. What it can't look into, it refuses. It never shows a pattern, and it
writes no file.

It searches the names of files, folders and links, and the bytes of every file, also inside gzip and in the texts of
PNG pictures: read as UTF-8, or as Latin-1 where they are not, and as UTF-16 where they are no text; line by line, and
with all lines joined, so that words split over a line end are found.

It also refuses files and folders that don't belong in it by their name: "key" anywhere in it, except in crates/ and
web/help/keys.md, "id_" at its beginning, and those in NAMES; and any file with the header of a private key.

FILE holds lines of "path<TAB>words": places that may be on the two maps of the world, and nowhere else. NAME and
ADDRESS are of who makes the commit. The name of the account may be in them, and an address of GitHub for no replies.

What it can't find: words in another encoding, such as base64, HTML entities or escapes, words that are hyphenated or
written in another way than in the list, and what a picture or a sound holds. That is for people to see.
"""
import bisect, collections, fnmatch, functools, getopt, os, re, stat, sys, unicodedata, warnings, zlib

# The one thing that may be there although its parts may be private words: where the project is, and its images.
ADDRESSES = "github.com/0xc0re/cqusdr", "ghcr.io/0xc0re/cqusdr"
# Not where a longer name goes on, though .git may end it, and ":-" may stand before it, as in compose.yml.
# The characters around it are for apart to judge.
EITHER = "|".join(map(re.escape, ADDRESSES))
HERE = re.compile(rf"(?:(?<![\w.-])|(?<=:-))(?:{EITHER})(?=(?:\.git)?\.*(?![\w.~%-])(.?))", re.S)
ACCOUNT = ADDRESSES[0].split("/")[1]
OF_THE_AUTHOR = re.compile(rf"(?<![\w.+-])(?:{ACCOUNT}(?![\w.@-])|[\w+-]+@users\.noreply\.github\.com(?![\w.-]))")
MAPS = "web/map-world.bin", "web/map-detail.bin"
LARGEST = 64 << 20
DEEPEST = 3
WIDTH = 160

NAMES = """*.pyc *.etheme *.wav *.cs16 *.opus *.mp3 *.ogg *.flac *.m4a *.sqlite *.db *.tar *.tar.gz *.tgz *.br *.pem *.p12 *.pfx
    .env .env.* .netrc .git .ssh id_* owner-* station*.toml private-words*.txt node_modules""".split()
# Written so that it doesn't find itself.
PRIVATE_KEY = re.compile(r"-{4,5} ?BEGIN (?:[\w ]* )?PRIVATE KEY(?: BLOCK)? ?-{4,5}|PuTTY-User-Key[-]File", re.I)
AT_THE_TOP = "config.toml", "countries.bin"

PACKED = b"PK\3\4", b"PK\5\6", b"PK\7\x08", b"\xfd7zXZ\0", b"\x28\xb5\x2f\xfd", b"7z\xbc\xaf\x27\x1c", b"Rar!\x1a\x07", b"\x04\x22\x4d\x18"
BZIP2 = re.compile(rb"BZh[1-9](?:1AY&SY|\x17rE8P\x90)")
PACKED_FROM_THE_START = re.compile(
    rb"[\x50-\x5f]\x2a\x4d\x18|\x5d\0\0|\x1f[\x9d\xa0]|LZIP|!<arch>\n|07070[127]|MSCF|wOFF|wOF2|%PDF-|PACK\0\0\0")
# More than the first three bytes, which come up by chance as well.
GZIP = re.compile(rb"\x1f\x8b\x08[\0-\x1f].{4}[\0\2\4][\0-\x0d\xff]", re.S)
UTF16_MARK = b"\xff\xfe", b"\xfe\xff", b"\0\0\xfe\xff"

PNG = b"\x89PNG\r\n\x1a\n"
PIXELS = b"IDAT", b"fdAT"
CHUNKS = set(b"IHDR PLTE IDAT IEND iDOT acTL fcTL fdAT tRNS cHRM gAMA iCCP sBIT sRGB cICP mDCV cLLI tEXt zTXt iTXt bKGD hIST pHYs sPLT eXIf tIME".split())


class Refused(Exception):
    """Why something can't be looked at."""


Word = collections.namedtuple("Word", "pattern compiled")


# The list

# Greps differ in whether é is a letter, so an edge of a word counts if it is one either way.
EDGE = r"(?:\b|(?a:\b))"


def for_python(pattern):
    """The pattern for Python, or None if it has more than what grep -E and Python read alike."""
    at, repeatable, parts = 0, False, []
    while at < len(pattern):
        c, begin = pattern[at], at
        if c < " " and c != "\t" or c == "\x7f":
            return None
        if pattern.startswith("\\b", at):
            parts.append(EDGE)
            at, repeatable = at + 2, False
            continue
        if c == "\\":
            after = pattern[at + 1 : at + 2]
            if not re.fullmatch(r"[!-/:-@\[-`{-~]", after) or after in "<>'`_":
                return None
            at, repeatable = at + 2, True
        elif c == "[":
            start = at + 1 + pattern.startswith("^", at + 1)
            end = pattern.find("]", start + 1)
            inside = pattern[start:end]
            if end < 0 or re.search(r"[\\\[]|--|&&|\|\||~~", inside):
                return None
            at, repeatable = end + 1, True
        elif c in "*+?{":
            times = re.compile(r"[*+?]|\{(?:[0-9]+(?:,[0-9]*)?|,[0-9]+)\}").match(pattern, at)
            if not times or not repeatable:
                return None
            at, repeatable = times.end(), False
        else:
            at, repeatable = at + 1, c not in "^$|("
        parts.append(pattern[begin:at])
    return "".join(parts)


def read_list(file):
    try:
        with open(file, "rb") as opened:
            lines = opened.read().split(b"\n")
    except OSError as error:
        raise Refused(f"couldn't read the list of words: {error.strerror}") from None
    if lines[-1] == b"":
        lines.pop()
    if not lines:
        raise Refused("the list of words is empty")
    words = []
    for number, line in enumerate(lines, 1):
        def wrong(why):
            return Refused(f"line {number} of the list of words {why}")
        try:
            pattern = line.decode()
        except UnicodeDecodeError:
            raise wrong("is not UTF-8") from None
        if "\r" in pattern:
            raise wrong("has a carriage return")
        if not pattern.strip():
            raise wrong("is empty, which would match everything")
        if pattern.startswith("\ufeff"):
            raise wrong("begins with a byte order mark")
        pattern = for_python(unicodedata.normalize("NFC", pattern))
        if pattern is None:
            raise wrong("has something that Python reads differently from grep -E, or not at all")
        try:
            with warnings.catch_warnings():
                warnings.simplefilter("error")
                compiled = re.compile(pattern, re.I)
        except (re.error, Warning, OverflowError, RecursionError):
            raise wrong("is no pattern that Python can read") from None
        if compiled.search("") or compiled.fullmatch("a", 1):
            raise wrong("matches where there is nothing, so everywhere")
        words.append(Word(pattern, compiled))
    return words


def read_allowed(file):
    """The places that may be on the maps, as pairs of the path and the bytes of the label."""
    try:
        with open(file, "rb") as opened:
            lines = opened.read().removesuffix(b"\n").split(b"\n")
    except FileNotFoundError:
        return set()
    except OSError as error:
        raise Refused(f"couldn't read what is allowed: {error.strerror}") from None
    pairs = set()
    for number, line in enumerate(lines if lines != [b""] else [], 1):
        try:
            path, words = line.decode().split("\t")
        except ValueError:
            path = words = ""
        if path not in MAPS or not words.strip() or not words.isprintable():
            raise Refused(f"line {number} of what is allowed is not one of the two maps, a tab and a place")
        pairs.add((path, words.encode()))
    return pairs


# Searching a text

def apart(c):
    """Whether this can't be part of a longer name. Bytes that are not UTF-8 could be letters of another encoding."""
    return not c or c in "\t\n\r\0" or unicodedata.category(c)[0] in "PSZ"


def addresses(text):
    """Where the address of the project stands, from and to."""
    return [found.span() for found in HERE.finditer(text) if apart(found[1]) and apart(text[: found.start()][-1:])] if any(a in text for a in ADDRESSES) else []


@functools.lru_cache(None)
def past(pattern, rest):
    """The pattern, but only where it ends with fewer than so many characters left, whichever way it has to match."""
    return re.compile(f"(?:{pattern})(?!(?s:.{{{rest}}}))", re.I)


def matches(word, text, spans):
    """Where the word is in the text and not wholly within one of the spans, or None."""
    at = 0
    while found := word.compiled.search(text, at):
        start, end = found.span()
        around = next((to for begin, to in spans if begin <= start < to), None)
        # A shorter match can hide a longer one from the same place that goes on past the address.
        if around is None or start == end or past(word.pattern, len(text) - around).match(text, start):
            return start
        at = start + 1
    return None


UNSEEN = dict.fromkeys(map(ord, "\u00ad\u200b\u200c\u200d\u2060\ufeff"))
# What a comment begins its lines with.
MARKS = re.compile(r"\s*(?:(?://[/!]?|/?\*+|#+|>|<!--|--)\s*)*")


def forms(text):
    """The text in the ways a word can be written in it: ü may be one letter or two, and ﬁ one letter."""
    if text.isascii():
        return {text}
    return {unicodedata.normalize("NFC", text), unicodedata.normalize("NFKC", text.translate(UNSEEN)).casefold()}


def find(text, words):
    """(line, text) of each finding, in the lines and in all of them joined."""
    for form in forms(text):
        starts, parts, size = [], [], 0
        for number, line in enumerate(form.split("\n"), 1):
            line = line.removesuffix("\r")
            if PRIVATE_KEY.search(line):
                yield number, "has the header of a private key"
            spans = addresses(line)
            if any(matches(word, line, spans) is not None for word in words):
                yield number, line.strip()
            starts.append(size)
            if part := " ".join(line[MARKS.match(line).end() :].split()):
                parts.append(part)
                size += len(part) + 1
        joined = " ".join(parts)
        spans = addresses(joined)
        for word in words:
            at = matches(word, joined, spans)
            if at is not None:
                yield bisect.bisect_right(starts, at), joined[at : at + WIDTH]


def readings(data):
    """The bytes as text, in each way that makes sense for them."""
    try:
        yield data.decode()
        if b"\0" not in data:
            return
    except UnicodeDecodeError:
        yield data.decode("utf-8", "surrogateescape")
        yield data.decode("latin-1")
    # No text, or not all of it, so there may be UTF-16 in it, from an even place or an odd one.
    for encoding in ("utf-16-le", "utf-16-be"):
        for start in (0, 1):
            yield data[start:].decode(encoding, "replace")
    yield data.replace(b"\0", b"").decode("latin-1")


# Looking into a file

def unpack(data, what, bits=zlib.MAX_WBITS):
    """One compressed piece in full, and what comes after it."""
    stream = zlib.decompressobj(bits)
    try:
        out = stream.decompress(data, LARGEST + 1)
    except zlib.error:
        raise Refused(f"is {what} that can't be unpacked") from None
    if len(out) > LARGEST:
        raise Refused(f"is {what} that becomes larger than {LARGEST >> 20} MiB")
    if not stream.eof:
        raise Refused(f"is {what} that ends too early")
    return out, stream.unused_data


def gunzip(data):
    parts, size = [], 0
    while data:
        part, data = unpack(data, "gzip", 16 + zlib.MAX_WBITS)
        parts.append(part)
        size += len(part)
        if size > LARGEST:
            raise Refused(f"is gzip that becomes larger than {LARGEST >> 20} MiB")
    return b"".join(parts)


def inside(data):
    """What is packed somewhere in other data."""
    if any(magic in data for magic in PACKED) or BZIP2.search(data):
        raise Refused("has something in it that is packed in a way it can't unpack")
    for found in GZIP.finditer(data):
        yield unpack(data[found.start() :], "or has in it gzip", 16 + zlib.MAX_WBITS)[0]


def inside_png(data):
    """What is packed in a picture, but for the pixels. All else is in its bytes as it is."""
    at, kind, pixels = len(PNG), None, [b""]
    while kind != b"IEND":
        size, kind = int.from_bytes(data[at : at + 4], "big"), data[at + 4 : at + 8]
        body, check = data[at + 8 : at + 8 + size], data[at + 8 + size : at + 12 + size]
        if len(check) != 4 or zlib.crc32(kind + body) != int.from_bytes(check, "big"):
            raise Refused("is a picture that is damaged")
        if kind not in CHUNKS:
            raise Refused(f"is a picture with a part of an unknown kind, {kind.decode('latin-1')}")
        at += 12 + size
        if kind == b"fcTL":
            pixels.append(b"")
        if kind in PIXELS:
            pixels[-1] += body[4:] if kind == b"fdAT" else body
            continue
        yield from inside(body)
        if kind in (b"tEXt", b"zTXt", b"iTXt") and body.lower().startswith(b"raw profile type"):
            raise Refused("is a picture with a profile written as numbers, which isn't searched")
        if kind in (b"zTXt", b"iCCP"):
            packed = re.fullmatch(rb"[^\0]*\0\0(.*)", body, re.S)
        elif kind == b"iTXt":
            packed = re.fullmatch(rb"[^\0]*\0(?:\0.|\x01\0)[^\0]*\0[^\0]*\0(.*)", body, re.S)
        else:
            continue
        if not packed:
            raise Refused("is a picture with a text that can't be read")
        if kind != b"iTXt" or body[body.index(b"\0") + 1]:
            text, more = unpack(packed[1], "a picture with a text")
            if more:
                raise Refused("is a picture with more behind a text")
            yield text
    if at != len(data):
        raise Refused("is a picture with something behind its end")
    for frame in pixels:
        if frame and unpack(frame, "a picture with pixels")[1]:
            raise Refused("is a picture with something behind its pixels")


def is_zlib(data):
    if len(data) < 2 or data[0] & 15 != 8 or int.from_bytes(data[:2], "big") % 31:
        return False
    try:
        stream = zlib.decompressobj()
        return stream.decompress(data, 1 << 16) != b"" or stream.eof
    except zlib.error:
        return False


def is_utf16(data):
    """Whether it says so, or is such a text as a whole. UTF-32 counts as well."""
    if data.startswith(UTF16_MARK):
        return True
    for encoding in ("utf-16-le", "utf-16-be", "utf-32-le", "utf-32-be") if b"\0" in data else ():
        try:
            text = data.decode(encoding)
        except UnicodeDecodeError:
            continue
        # Numbers can look like Chinese, but no text goes without spaces, digits or line ends for long.
        if all(c.isprintable() or c in "\t\r\n" for c in text) and sum(map(str.isascii, text)) * 8 >= len(text):
            return True
    return False


def without_places(data, places):
    """An unpacked map with spaces instead of the labels that are just these places. docs/map-data.md has the format."""
    at, out = 4, bytearray(data)

    def number():
        nonlocal at
        value = shift = 0
        while True:
            value |= (data[at] & 127) << shift
            at, shift = at + 1, shift + 7
            if data[at - 1] < 128:
                return value

    try:
        while at < len(data):
            _, kind, _, _, size = (number() for _ in range(5))
            end = at + size
            while kind == 7 and at < end:
                *_, length = (number() for _ in range(5))
                if data[at : at + length] in places:
                    out[at : at + length] = b" " * length
                at += length
            if kind == 7 and at != end:
                return data
            at = end
    except IndexError:
        return data
    return bytes(out) if data.startswith(b"CQM1") and at == len(data) else data


def look(data, words, places=(), depth=0):
    """(line, text) of each finding in the bytes of a file, also in what is packed in them."""
    if depth > DEEPEST:
        raise Refused(f"has something packed more than {DEEPEST} times")
    if data.startswith(b"\x1f\x8b"):
        content = gunzip(data)
        packed = [without_places(content, places) if places else content]
    elif data.startswith(PNG):
        packed = inside_png(data)
    elif PACKED_FROM_THE_START.match(data) or data[257:262] == b"ustar" or is_zlib(data):
        raise Refused("is packed in a way it can't unpack")
    else:
        packed = list(inside(data))
    if not data.startswith((PNG, b"\x1f\x8b")) and is_utf16(data):
        raise Refused("is UTF-16 or UTF-32, and only UTF-8 belongs in it")
    for content in packed:
        yield from look(content, words, depth=depth + 1)
    for text in readings(data):
        yield from find(text, words)


# The folder

def belongs(path, is_folder):
    name, low = path.rsplit("/", 1)[-1], path.lower()
    if low in AT_THE_TOP or any(fnmatch.fnmatchcase(name.lower(), pattern) for pattern in NAMES):
        return False
    return "key" not in name.lower() or path.startswith("crates/") or path == "web/help/keys.md" and not is_folder


def read_file(path):
    with open(os.open(path, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK), "rb") as file:
        about = os.fstat(file.fileno())
        if not stat.S_ISREG(about.st_mode):
            raise Refused("is no longer a file")
        if about.st_size > LARGEST:
            raise Refused(f"is larger than {LARGEST >> 20} MiB")
        data = file.read()
    if len(data) != about.st_size:
        raise Refused("couldn't be read in full")
    return data


def search(top, words, allowed):
    """(where, what) of all that must not be public. The names inside are bytes, as they needn't be UTF-8."""
    files = 0

    def in_name(text):
        return any(word.compiled.search(form) for word in words for form in forms(text))

    def folder(path):
        nonlocal files
        with os.scandir(os.path.join(top, path)) as entries:
            entries = sorted(entries, key=lambda entry: entry.name)
        for entry in entries:
            inside = os.path.join(path, entry.name)
            shown = inside.decode("utf-8", "backslashreplace")
            try:
                name = inside.decode()
            except UnicodeDecodeError:
                yield shown, "has a name that is not UTF-8"
                continue
            if "\n" in name:
                yield shown, "has a name of more than one line"
                continue
            if any(map(in_name, (os.path.basename(name), name, f"./{name}"))):
                yield shown, "has a private word in its name"
            if not belongs(name, entry.is_dir(follow_symlinks=False)):
                yield shown, "doesn't belong in it, by its name"
            try:
                kind = entry.stat(follow_symlinks=False).st_mode
                if stat.S_ISLNK(kind):
                    yield shown, "is a link"
                    if in_name(os.readlink(entry.path).decode("utf-8", "surrogateescape")):
                        yield shown, "has a private word in its target"
                elif stat.S_ISDIR(kind):
                    yield from folder(inside)
                elif stat.S_ISREG(kind):
                    files += 1
                    said = set()
                    places = {place for path, place in allowed if path == name}
                    for number, line in look(read_file(entry.path), words, places):
                        if number not in said:
                            said.add(number)
                            yield f"{shown}:{number}", line
                else:
                    yield shown, "is neither a file nor a folder"
            except Refused as why:
                yield shown, str(why)
            except OSError as error:
                yield shown, f"couldn't be read: {error.strerror}"

    try:
        yield from folder(b"")
    except OSError as error:
        yield "the folder", f"couldn't be read: {error.strerror}"
        return
    if not files:
        yield "the folder", "has no file in it"


def say(text):
    try:
        print("".join(c if c.isprintable() else "?" for c in text)[:WIDTH], file=sys.stderr)
    except OSError:
        pass  # Such as a full disk. How it ends says enough.


def main(given):
    try:
        options, given = getopt.getopt(given, "", ["allowed=", "name=", "email="])
        file, top = given
    except (getopt.GetoptError, ValueError):
        raise Refused("say which list of words, and which folder") from None
    options = dict(options)
    words = read_list(file)
    allowed = read_allowed(options["--allowed"]) if "--allowed" in options else set()
    found = False
    for option, what in (("--name", "name"), ("--email", "address")):
        for form in forms(options.get(option, "")):
            spans = [own.span() for own in OF_THE_AUTHOR.finditer(form)]
            if any(matches(word, form, spans) is not None for word in words):
                found = True
                say(f"the {what} of the author has a private word in it")
    for where, what in search(os.fsencode(top), words, allowed):
        found = True
        say(f"{where}: {what}")
    return 1 if found else 0


if __name__ == "__main__":
    try:
        code = main(sys.argv[1:])
    except Refused as why:
        code = 1
        say(f"private-words.py: {why}")
    except Exception as error:
        # Only its kind: what it says could quote the list.
        code = 1
        say(f"private-words.py: stopped by {type(error).__name__}")
    # Python itself would end with another number if what was said couldn't be written.
    try:
        sys.stderr.flush()
    finally:
        os._exit(code)
