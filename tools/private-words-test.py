#!/usr/bin/env python3
"""Tests tools/private-words.py, and tools/public-copy.sh that runs it, with made-up words and trees."""
import bz2, gzip, hashlib, io, lzma, os, pathlib, re, shutil, struct, subprocess, sys, tarfile, tempfile, unittest, zipfile, zlib

TOOLS = pathlib.Path(__file__).resolve().parent
PROGRAM = TOOLS / "private-words.py"
# In pieces, as the real list would find the address, or parts of it, in this file.
OWNER = "".join(["0x", "c0", "re"])
PROJECT = "".join(["cq", "usdr"])
ADDRESS = "/".join(["".join(["git", "hub.com"]), OWNER, PROJECT])
WORDS = ["zebrafish", OWNER]


def number(n):
    return bytes([n]) if n < 128 else bytes([n & 127 | 128]) + number(n >> 7)


def world(*names, lines=b"\2\1\1\3\3"):
    """A map as tools/map-data.py writes it: a block of land and one of names."""
    body = b"".join(number(2) + number(3) + number(300) + number(5) + number(len(name.encode())) + name.encode() for name in names)
    return gzip.compress(b"CQM1" + bytes([3, 0, 1, 1]) + number(len(lines)) + lines + bytes([3, 7, 1, 1]) + number(len(body)) + body)


def png(*chunks, pixels=zlib.compress(b"\0\0"), after=()):
    """A picture with these chunks beside the ones it needs."""
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    head = chunk(b"IHDR", struct.pack(">IIBBBBB", 1, 1, 8, 0, 0, 0, 0))
    return b"\x89PNG\r\n\x1a\n" + head + b"".join(chunk(*c) for c in (*chunks, (b"IDAT", pixels), *after, (b"IEND", b"")))


class Trees(unittest.TestCase):
    def folder(self):
        made = pathlib.Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, made)
        return made

    def tree(self, files):
        root = self.folder() / "tree"
        root.mkdir()
        for name, data in files.items():
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            (root / name).write_bytes(data.encode() if isinstance(data, str) else data)
        return root

    def list_of(self, words):
        data = words if isinstance(words, bytes) else "".join(f"{word}\n" for word in words).encode()
        file = self.folder() / "words"
        file.write_bytes(data)
        return file

    def run_it(self, root, words=WORDS, options=(), **more):
        more = {"stdout": subprocess.PIPE, "stderr": subprocess.PIPE, **more}
        return subprocess.run([sys.executable, str(PROGRAM), *options, str(self.list_of(words)), str(root)], **more)

    def passes(self, files, words=WORDS, options=()):
        done = self.run_it(files if isinstance(files, pathlib.Path) else self.tree(files), words, options)
        self.assertEqual((done.returncode, done.stdout, done.stderr), (0, b"", b""), (files, words))

    def refuses(self, files, says, words=WORDS, options=()):
        done = self.run_it(files if isinstance(files, pathlib.Path) else self.tree(files), words, options)
        said = done.stderr.decode()
        self.assertEqual(done.returncode, 1, (files, words, said))
        self.assertRegex(said, says)
        self.assertNotIn("Traceback", said)
        return said


class TheList(Trees):
    def refuses_list(self, words, line):
        said = self.refuses({"a.md": "x\n"}, rf"line {line}\b" if line else "list", words)
        self.assertNotIn("quokka", said)

    def test_missing_empty_or_a_folder(self):
        self.refuses_list(b"", None)
        for name in ("gone", "."):
            done = subprocess.run([sys.executable, str(PROGRAM), str(self.folder() / name), str(self.tree({"a": "x"}))], capture_output=True)
            self.assertEqual(done.returncode, 1)
            self.assertNotIn(b"Traceback", done.stderr)

    def test_an_empty_line(self):
        for words in (b"quokka\n\nzebrafish\n", b"quokka\n \t\nzebrafish\n", b"quokka\n\n"):
            self.refuses_list(words, 2)

    def test_a_carriage_return(self):
        self.refuses({"a.md": "x\n"}, "line 2 .*carriage return", b"zebrafish\nquokka\r\n")

    def test_what_is_not_utf8_or_begins_with_a_mark(self):
        self.refuses_list(b"zebrafish\nquokka\xfc\n", 2)
        self.refuses_list(b"\xef\xbb\xbfquokka\n", 1)
        self.refuses_list(b"zebrafish\nquo\0kka\n", 2)

    def test_what_python_cannot_compile(self):
        for pattern in ("quokka(", "quokka)", "quokka[a", "quokka{3,2}", "quokka[z-a]", "quokka\\"):
            self.refuses_list(["zebrafish", pattern], 2)

    def test_what_python_reads_differently(self):
        for pattern in (
            "[[:space:]]quokka", r"\<quokka", r"quokka\>", r"\`quokka", r"quokka\'", "[[.a.]]quokka", "[[=a=]]quokka", r"[\]quokka",
            r"[\d]quokka", r"\dquokka", r"quokka\Z", r"\Aquokka", r"quokka\n", r"\x71uokka", "(?:quokka)", "(?i)quokka", "quokka(?=x)",
            "quokka+?", "quokka*+", "quokka{2}?", "quokka{x", "{quokka", "*quokka", "(*quokka)", "a|*quokka", "^*quokka", "quokka[a--b]", "quokka[a&&b]",
        ):
            self.refuses_list(["zebrafish", pattern], 2)

    def test_what_fits_everywhere(self):
        for pattern in ("(quokka)?", "quokka|", "x*", "^$"):
            self.refuses_list(["zebrafish", pattern], 2)

    def test_patterns_as_grep_reads_them(self):
        for pattern, text in (
            (r"zeb\.ra", "ZEB.RA"), ("z[aeiou]b{1,2}ra", "zebbra"), ("zeb(ra|u)s?", "a zebu"), ("^zeb", "zebra"), ("ra$", "zebra"),
            ("z[^a]b", "zeb"), ("z[]e]b", "z]b"), ("zeb{,2}ra", "zera"), (r"zeb\+ra", "zeb+ra"), ("zeb ra", "zeb ra"), ("zebra-fish", "x zebra-fish"),
        ):
            self.refuses({"a.md": f"x\n{text}\n"}, r"a\.md:2", [pattern])
            self.passes({"a.md": "x zebra x\n" if pattern in ("^zeb", "ra$") else "zabbbra\n"}, [pattern])

    def test_the_edge_of_a_word(self):
        """Greps differ in whether é is a letter, so an edge counts if it is one either way."""
        for pattern, text in ((r"\bzeb\b", "a zeb."), (r"zeb\b", "zebé"), (r"zebé\b", "zebé x"), (r"\bzeb", "ézeb"), (r"zeb\b", "zeb²")):
            self.refuses({"a.md": f"{text}\n"}, r"a\.md:1", [pattern])
            self.refuses({"a.md": f"{text}\n".encode("latin-1")}, r"a\.md:1", [pattern])
        self.passes({"a.md": "zebra azeb zeb_ zeb2\n"}, [r"\bzeb\b"])
        self.passes({"a.md": f"{ADDRESS}\n"}, [rf"\b{OWNER}\b", rf"\b{PROJECT}\b"])
        self.refuses({"a.md": f"{ADDRESS} x\n"}, r"a\.md:1", [rf"\b{PROJECT}\b x"])
        self.refuses({"a.md": "zeb\\b\n"}, r"a\.md:1", [r"zeb\\b"])
        for pattern in (r"quokka\b*", r"quokka\B", r"quokka\w", r"quokka\s", r"[\b]quokka", r"\b"):
            self.refuses_list(["zebrafish", pattern], 2)

    def test_a_last_line_without_an_end_counts(self):
        self.refuses({"a.md": "a quokka\n"}, r"a\.md:1", b"zebrafish\nquokka")


class TheAddress(Trees):
    def test_it_passes(self):
        a = ADDRESS
        for text in (a, f"https://{a}\n", f"[a](https://{a}/issues), {a}.\n", f"{a} {a}\n", f"git clone https://{a}.git\n", f"{a}.git/x {a}.git.\n",
                     f"“{a}”, «{a}», {a}…\n", f'"{a}" <{a}> ({a}) {a}, {a}; {a}: {a}! {a}? {a}#x {a}\tx\n', f"{a}...\n", f"\xff {a}\n".encode("latin-1")):
            self.passes({"a.md": text})

    def test_the_address_of_its_images_passes(self):
        image = ADDRESS.replace("".join(["git", "hub.com"]), "ghcr.io")
        for text in (image, f"{image}:latest", f"{image}:0.3.0-source x", f"oci://{image}:latest", f'"${{NAME:-{image}:latest}}"'):
            self.passes({"a.md": f"{text}\n"})
        for text in (f"x{image}", f"x-{image}", f"-{image}", f"{image}-old", f"{image}x:1", f"{image}:latest {OWNER}", f"{image}:{OWNER}", image.replace("ghcr.io", "ghcr.example")):
            self.refuses({"a.md": f"{text}\n"}, r"a\.md:1")

    def test_a_longer_name_is_found(self):
        a = ADDRESS
        for text in [a + end for end in ("x", "2", "-old", "_old", "~", "%20", ".x", ".2", ".-", "._", ".~", ".%", "..x", ".github", ".git-old", ".git.x", ".gitx", ".git_", "é", "\u0301", "\u200bx")]:
            self.refuses({"a.md": f"b\n{text}\n"}, r"a\.md:2")
        for text in [before + a for before in ("x", "2", ".", "-", "_", "www.", "é")]:
            self.refuses({"a.md": f"{text}\n"}, r"a\.md:1")
        for text in (f"{a}é\n", f"{a}.é\n", f"{a}.gité\n", f"é{a}\n"):
            self.refuses({"a.md": text.encode("latin-1")}, r"a\.md:1")

    def test_nothing_else_is_exempt(self):
        a = ADDRESS
        for text in (a.upper(), a.replace("/", " "), f"{a} by {OWNER}", f"{OWNER} {a}", a.rsplit("/", 1)[0] + "/other", f"{a}/{OWNER}", f"{a} zebrafish", f"zebrafish {a}"):
            self.refuses({"a.md": f"{text}\n"}, r"a\.md:1")

    def test_a_word_into_it_or_out_of_it(self):
        a, far = ADDRESS, "y" * 250
        for words, text in (
            ([PROJECT + " shack"], f"{a} shack"), (["see github"], f"see {a}"), ([PROJECT + "(.shack)?"], f"{a} shack"),
            ([OWNER, f"{OWNER[2:]}/{PROJECT} shack"], f"x {a} shack"), ([PROJECT + ", by"], f"{a} and {a}, by hand"),
            ([f"zeb.*{OWNER}"], f"zeb{far}{a}"), ([f"{OWNER}.*zeb"], f"{a} {far} zeb"), ([OWNER, f"(c0|{PROJECT}|{PROJECT} s)"], f"{a} s"),
            ([PROJECT + r"\.git"], f"{a}.git"), (["/"], f"/{a}"), ([PROJECT + "$", PROJECT + " x"], f"{a} x"),
            ([f"{OWNER}/{PROJECT}|{OWNER}/{PROJECT} and"], f"{a} and {a}"),
        ):
            self.refuses({"a.md": f"{text}\n"}, r"a\.md:1", words)
            self.refuses({"a.md": f"\0\xff {text}\n".encode("latin-1")}, r"a\.md:1", words)

    def test_a_word_wholly_inside_passes(self):
        self.passes({"a.md": f"at https://{ADDRESS}, and {ADDRESS}\n"}, [OWNER, PROJECT, f"{OWNER}/{PROJECT}", "github", f"{PROJECT}( shack)?", f"{PROJECT}$"])

    def test_not_in_names(self):
        self.refuses({f"{ADDRESS}/a.md": "x\n"}, "name")


class WhereItLooks(Trees):
    def test_a_clean_tree(self):
        self.passes({"a.md": "x\n", "b/c.md": "", "d.bin": bytes(range(256)) * 9, "p.png": png((b"tEXt", b"Title\0Radio"))})

    def test_contents_with_file_and_line(self):
        said = self.refuses({"b/a.md": "one\ntwo Zebrafish\n", "c.md": "zebrafish\n"}, r"(?m)^b/a\.md:2: two Zebrafish$")
        self.assertRegex(said, r"(?m)^c\.md:1: ")

    def test_what_is_said_is_cut_and_safe_for_a_terminal(self):
        said = self.refuses({"a.md": "zebrafish \x1b[2J " + "y" * 500 + "\n"}, "a.md:1")
        self.assertNotIn("\x1b", said)
        self.assertLessEqual(max(map(len, said.splitlines())), 160)

    def test_it_never_shows_the_pattern(self):
        self.assertNotIn("br?a", self.refuses({"a.md": "zebra\n"}, "a.md:1", ["zebr?a"]))

    def test_names_of_files_and_folders(self):
        self.refuses({"Zebrafish.md": "x\n"}, "name")
        self.refuses({"a/zebrafish/b.md": "x\n"}, "name")
        self.refuses({"a/b.md": "x\n"}, "name", ["a/b"])
        self.refuses({"a/b.md": "x\n"}, "name", ["^b"])
        root = self.tree({"a.md": "x\n"})
        (root / "zebrafish").mkdir()
        self.refuses(root, "name")

    def test_any_link(self):
        for target in ("a.md", "gone", "."):
            root = self.tree({"a.md": "x\n"})
            (root / "b").symlink_to(target)
            self.refuses(root, "b: .*link")
        root = self.tree({"a.md": "x\n"})
        (root / "b").symlink_to("/home/zebrafish")
        self.refuses(root, "(?m)^b: .*target")
        (root / "zebrafish").symlink_to("a.md")
        self.refuses(root, "(?m)^zebrafish: .*name")

    def test_what_is_no_file(self):
        root = self.tree({"a.md": "x\n"})
        os.mkfifo(root / "b")
        self.refuses(root, "(?m)^b: ")

    def test_letters_beyond_ascii(self):
        for data in ("ZÜRICH\n".encode(), "ZÜRICH\n".encode("latin-1"), "zürich\n".encode("latin-1"), "é zürich".encode() + b"\xff\n", b"\xc3 z\xfcrich\n"):
            self.refuses({"a.md": data}, r"a\.md:1", ["zürich"])
        self.refuses({"a.md": "zu\u0308rich\n"}, r"a\.md:1", ["zürich"])
        self.refuses({"zu\u0308rich.md": "x\n"}, "name", ["zürich"])

    def test_binary_files(self):
        self.refuses({"a.bin": b"\0\1\xff\n\0 zebrafish\0"}, r"a\.bin:2")

    def test_gzip_whatever_its_name(self):
        for data in (gzip.compress(b"x\nzebrafish\n"), gzip.compress(b"x\n") + gzip.compress(b"zebrafish\n"), gzip.compress(gzip.compress(b"x\nzebrafish\n"))):
            self.refuses({"map.bin": data}, r"map\.bin.*:2")
        self.passes({"map.bin": gzip.compress(f"x {ADDRESS}\n".encode())})
        named = io.BytesIO()
        with gzip.GzipFile("zebrafish", "wb", fileobj=named) as file:
            file.write(b"x")
        self.refuses({"map.bin": named.getvalue()}, r"map\.bin:1")

    def test_gzip_that_cannot_be_read_in_full(self):
        whole = gzip.compress(b"x\n" * 1000)
        for data in (whole[:-9], whole + b"more", whole[:12] + b"\xff" * 9 + whole[21:], b"\x1f\x8b", gzip.compress(whole[:-9])):
            self.refuses({"map.bin": data}, "map.bin.*gzip")

    def test_gzip_in_gzip_without_an_end(self):
        data = b"x\n"
        for _ in range(5):
            data = gzip.compress(data)
        self.refuses({"map.bin": data}, "map.bin.*more than 3 times")

    def test_gzip_that_becomes_too_large(self):
        self.refuses({"map.bin": gzip.compress(bytes(65 << 20))}, "map.bin.*larger")

    def test_utf16_text_is_refused(self):
        text = "Radio for all\n"
        for data in (text.encode("utf-16"), text.encode("utf-16-le"), text.encode("utf-16-be"), text.encode("utf-32"), text.encode("utf-32-le"), "Ω".encode("utf-16"),
                     b"\xfe\xff" + "Ω".encode("utf-16-be")):
            self.refuses({"a.md": data}, "a.md: .*UTF-16")
            self.refuses({"a.md": gzip.compress(data)}, "a.md.*UTF-16")

    def test_utf16_in_other_data_is_searched(self):
        for encoding in ("utf-16-le", "utf-16-be", "utf-32-le"):
            for before in (b"\0\1\1\0", b"\0\1\1\0\1", b"\xff\xd8\xff\xe1\1\0"):
                self.passes({"a.jpg": before + "Display for all".encode(encoding) + b"\3\xff"})
                self.refuses({"a.jpg": before + "by Zebrafish".encode(encoding) + b"\3\xff"}, "a.jpg:1")
        self.refuses({"a.jpg": b"\0\1\1\0\1" + "Łódź".encode("utf-16-be") + b"\xff"}, "a.jpg:1", ["łódź"])
        profile = b"\0\0\2\0mluc" + "Display".encode("utf-16-be") + b"\xff"
        self.passes({"p.png": png((b"iCCP", b"P\0\0" + zlib.compress(profile)))})
        self.refuses({"p.png": png((b"iCCP", b"P\0\0" + zlib.compress(profile + "zebrafish".encode("utf-16-be"))))}, "p.png")

    def test_words_split_over_lines(self):
        for text in ("a zebra\nfish b", "a zebra\r\n  fish", "zebra \t fish", "// a zebra\n// fish", "  /// zebra\n  /// fish", "//! zebra\n//! fish", "# zebra\n# fish",
                     "/*\n * zebra\n * fish", "> zebra\n> > fish", "<!-- zebra\n<!-- fish", "-- zebra\n-- fish", "zebra\n\n\nfish", "é zebra\n// fish"):
            said = self.refuses({"a.md": f"x\n{text}\n"}, r"a\.md:\d", ["zebra fish"])
            line = f"x\n{text}".split("zebra")[0].count("\n") + 1
            self.assertIn(f"a.md:{line}:", said)
        self.passes({"a.md": f"see {ADDRESS}\nzebra\n"}, ["zebra fish", OWNER])
        self.refuses({"a.md": f"see {ADDRESS}\n// shack\n"}, r"a\.md:1", [PROJECT + " shack"])

    def test_other_ways_to_write_a_letter(self):
        for text in ("zebra\u00adfish", "ｚｅｂｒａｆｉｓｈ", "zebraﬁsh", "ZEBRAFI\u017fH"):
            self.refuses({"a.md": text + "\n"}, r"a\.md:1")
            self.refuses({f"{text}.md": "x\n"}, "name")
        self.refuses({"a.md": "Zebraß\n"}, r"a\.md:1", ["zebrass"])
        self.refuses({"a.bin": b"\0\1\1\0a\0z\xfcrich\0b"}, r"a\.bin:1", [r"\bzürich\b"])
        self.refuses({"a.md": "zürich\n"}, r"a\.md:1", ["zu\u0308rich"])

    def test_the_end_of_a_line_before_a_carriage_return(self):
        self.refuses({"a.md": "a zebra\r\nmore\n"}, r"a\.md:1", ["zebra$"])

    def test_packed_data_behind_other_data(self):
        for before in (b"x\n", b"\0\1\2", bytes(range(32, 128)) * 50):
            self.refuses({"a.bin": before + gzip.compress(b"x\nzebrafish\n")}, "a.bin")
            self.passes({"a.bin": before + gzip.compress(b"x\n")})
            self.refuses({"a.bin": before + gzip.compress(b"x\n" * 99)[:-6]}, "a.bin: .*gzip")
            self.refuses({"a.bin": before + bz2.compress(b"x")}, "a.bin: .*unpack")
        self.passes({"a.bin": b"\0\x1f\x8b\x08\xff noise"})

    def test_other_archives(self):
        zipped, tarred = io.BytesIO(), io.BytesIO()
        with zipfile.ZipFile(zipped, "w", zipfile.ZIP_DEFLATED) as file:
            file.writestr("a", "x")
        with tarfile.open(fileobj=tarred, mode="w") as file:
            file.addfile(tarfile.TarInfo("a"))
        for data in (zipped.getvalue(), b"#!/bin/sh\n" + zipped.getvalue(), tarred.getvalue(), lzma.compress(b"x"), lzma.compress(b"x", lzma.FORMAT_ALONE), bz2.compress(b"x"),
                     bz2.compress(b""), b"\x28\xb5\x2f\xfd\x04\0\1\0\0x", b"7z\xbc\xaf\x27\x1c\0", b"Rar!\x1a\x07\0", zlib.compress(b"x"), zlib.compress(b"x", 1), b"wOF2\0\1", b"%PDF-1.7\n"):
            self.refuses({"a.bin": data}, "a.bin: .*unpack")
            self.refuses({"a.bin": gzip.compress(data)}, "a.bin.*unpack")
        self.passes({"a.md": "x^2 and BZh, PK\n"})

    def test_text_in_pictures(self):
        hidden = zlib.compress(b"by zebrafish")
        for chunk in ((b"tEXt", b"Author\0zebrafish"), (b"iTXt", b"Author\0\0\0\0\0zebrafish"), (b"zTXt", b"Author\0\0" + hidden),
                      (b"iTXt", b"Author\0\1\0en\0Author\0" + hidden), (b"iCCP", b"Author\0\0" + hidden)):
            self.refuses({"p.png": png(chunk)}, "p.png")
        self.passes({"p.png": png((b"zTXt", b"Author\0\0" + zlib.compress(b"someone")))})

    def test_pictures_that_cannot_be_read_in_full(self):
        fine, hidden = png(), zlib.compress(b"x" * 99)
        for data in (fine[:-5], fine + b"x", fine[:20] + b"\7" + fine[21:], png((b"zTXt", b"Author\0\0" + hidden[:-6])), png((b"zTXt", b"Author\0\0" + hidden + b"x")),
                     png((b"zTXt", b"Author\0\1" + hidden)), png((b"zTXt", b"Author")), png((b"iTXt", b"Author\0\2\0\0\0x")), png((b"puTe", hidden)),
                     png((b"zTXt", b"Author\0\0" + zlib.compress(bytes(65 << 20)))), png(pixels=zlib.compress(b"\0\0") + b"x"), png(pixels=zlib.compress(b"\0\0")[:-3]),
                     png(after=[(b"fcTL", b"x"), (b"fdAT", b"\0\0\0\1" + zlib.compress(b"\0\0") + b"x")])):
            self.refuses({"p.png": data}, "p.png: .*picture")
        self.refuses({"p.png": png((b"puTe", hidden))}, "puTe")
        self.refuses({"p.png": png((b"tEXt", b"Note\0" + gzip.compress(b"zebrafish")))}, "p.png")

    def test_profiles_written_as_numbers(self):
        raw = b"\nexif\n    9\n" + b"zebrafish".hex().encode() + b"\n"
        for chunk in ((b"tEXt", b"Raw profile type exif\0" + raw), (b"zTXt", b"Raw profile type APP1\0\0" + zlib.compress(raw)), (b"iTXt", b"raw Profile type xmp\0\0\0\0\0" + raw)):
            self.refuses({"p.png": png(chunk)}, "p.png: .*picture")

    def test_pictures_as_programs_write_them(self):
        frame = b"\0\0\0\1" + zlib.compress(b"\0\0")
        self.passes({"p.png": png((b"iDOT", b"\0\0\0\2"), (b"acTL", b"x"), (b"fcTL", b"x"), after=[(b"fcTL", b"x"), (b"fdAT", frame[:9]), (b"fdAT", b"\0\0\0\2" + frame[9:]), (b"fcTL", b"x"), (b"fdAT", frame)])})

    def test_three_thousand_files(self):
        files = {f"d{n % 7}/{'long' * 20}{n}.md": "x\n" for n in range(3000)}
        self.passes(files)
        for name in (min(files), max(files), f"d3/{'long' * 20}1501.md"):
            self.refuses({**files, name: "zebrafish\n"}, re.escape(name) + ":1")

    @unittest.skipIf(os.geteuid() == 0, "root can read every file")
    def test_what_cannot_be_read(self):
        root = self.tree({"a.md": "x\n", "b/c.md": "x\n"})
        for name in ("a.md", "b"):
            (root / name).chmod(0)
            self.refuses(root, f"(?m)^{name}: .*read")
            (root / name).chmod(0o755)
        self.passes(root)

    def test_a_folder_that_is_missing_empty_or_a_file(self):
        self.refuses(self.folder() / "gone", "read")
        self.refuses(self.folder(), "no file")
        self.refuses(self.tree({"a.md": "x\n"}) / "a.md", "read")

    def test_a_full_disk(self):
        root = self.tree({"a.md": "zebrafish\n"})
        with open("/dev/full", "w") as full:
            self.assertEqual(self.run_it(root, stdout=full, stderr=full).returncode, 1)
        # It writes nothing anywhere, so a full disk can't make it miss something.
        env = {**os.environ, "TMPDIR": "/dev/full"}
        self.assertEqual(self.run_it(root, env=env).returncode, 1)
        self.assertEqual(self.run_it(self.tree({"a.md": "x\n"}), env=env).returncode, 0)

    def test_wrong_use(self):
        for given in ([], ["a"], ["a", "b", "c"], ["--other", "a", "b", "c"], ["a", "b", "--allowed"]):
            self.assertEqual(subprocess.run([sys.executable, str(PROGRAM), *given], capture_output=True).returncode, 1)


class AllowedInTheMaps(Trees):
    MAPS = "web/map-world.bin", "web/map-detail.bin"

    def allowed(self, text):
        file = self.folder() / "allowed"
        file.write_bytes(text if isinstance(text, bytes) else text.encode())
        return "--allowed", str(file)

    def test_a_whole_label_of_the_two_maps(self):
        for path in self.MAPS:
            given = self.allowed(f"{path}\tNew Zebrafish\n")
            tree = {path: world("Ab", "New Zebrafish", "Cd", "New Zebrafish")}
            self.passes(tree, options=given)
            self.refuses(tree, re.escape(path))
            self.refuses(tree, re.escape(path), options=self.allowed(""))
            other = next(one for one in self.MAPS if one != path)
            self.refuses({other: tree[path]}, re.escape(other), options=given)
        self.passes({"web/map-world.bin": world("Zebrafish Ö")}, options=self.allowed("web/map-world.bin\tZebrafish Ö\n"))

    def test_nothing_else_in_that_file(self):
        given = self.allowed("web/map-world.bin\tZebrafish\n")
        fine = world("Zebrafish")
        for data in (world("Zebrafish Bay"), world("New Zebrafish"), world("zebrafish"), world("Zebrafish", "Zebrafish Bay"), world("Zebrafish", OWNER), world("Zebrafish", lines=b"Zebrafish"),
                     world("Zebrafish", lines=b"\x09Zebrafish"), fine + gzip.compress(b"Zebrafish"), gzip.compress(gzip.decompress(world("Zebrafish", "Ab"))[:-1]), gzip.compress(b"x" + gzip.decompress(fine)),
                     # A label that goes on past the end of its block.
                     gzip.compress(b"CQM1" + bytes([3, 7, 1, 1, 5, 2, 3, 1, 5, 9]) + b"Zebrafish" + b"x" * 93),
                     gzip.decompress(fine), gzip.compress(fine), b"Zebrafish\n"):
            self.refuses({"web/map-world.bin": data}, "map-world", options=given)
        for path in ("web/map-world.bin2", "map-world.bin", "x/web/map-world.bin", "Web/map-world.bin", "a.md"):
            self.refuses({path: fine}, re.escape(path), options=given)

    def test_the_file_itself(self):
        self.refuses({"web/map-world.bin": world("Zebrafish")}, "map-world", options=("--allowed", str(self.folder() / "gone")))
        self.passes({"a.md": "x\n"}, options=("--allowed", str(self.folder() / "gone")))
        self.refuses({"a.md": "x\n"}, "allowed", options=("--allowed", str(self.folder())))
        fine = "web/map-world.bin\tQuokka\n"
        for wrong in (b"\n", b"web/style.css\tQuokka\n", b"web/map-world.bin Quokka\n", b"web/map-world.bin\t\n", b"web/map-world.bin\tQuokka\r\n", b"web/map-world.bin\tQu\xff\n",
                      b"./web/map-world.bin\tQuokka\n", b"web/map-world.bin\tQuokka\tx\n"):
            said = self.refuses({"a.md": "x\n"}, r"line 2\b.*allowed", options=self.allowed(fine.encode() + wrong))
            self.assertNotIn("Quokka", said)


class WhoMadeIt(Trees):
    def test_name_and_address(self):
        noreply = "@users." + "noreply.git" + "hub.com"
        for name, email in (("the authors", "noreply@receiver.example"), (OWNER, f"123+{OWNER}{noreply}"), (f"{OWNER} and others", f"zebrafish{noreply}")):
            self.passes({"a.md": "x\n"}, options=("--name", name, "--email", email))
        for name, email in (("Zebrafish", "a@receiver.example"), ("x", "zebrafish@receiver.example"), (f"{OWNER} Zebrafish", f"{OWNER}{noreply}"), (f"{OWNER}2", "x"), (f"my{OWNER}", "x"), ("x", f"{OWNER}@receiver.example"),
                            ("x", f"{OWNER}{noreply}.example"), ("x", f"zebrafish {OWNER}{noreply}"), ("zebra\u00adfish", "x")):
            said = self.refuses({"a.md": "x\n"}, "author", options=("--name", name, "--email", email))
            self.assertNotIn("a.md", said)

    def test_files_gain_nothing_by_it(self):
        self.refuses({"a.md": f"{OWNER}\n"}, r"a\.md:1", options=("--name", OWNER, "--email", f"{OWNER}@users." + "noreply.git" + "hub.com"))


class NamesThatDontBelong(Trees):
    def test_files_and_folders(self):
        for name in ("a.pyc", "a.wav", "a.cs16", "a.etheme", "a.tar", "a.tgz", ".env", "owner-x", "station-1.toml", "my-Keys.md", "owner_key", "API-KEY.txt", "a.pem", "privatekey.txt", "sshkey", "apikeys.json", "monkey.md", "id_rsa", "id_ed25519.pub", "id_deploy", ".ssh",
                     "a.opus", "a.mp3", "a.ogg", "a.flac", "a.m4a", "a.sqlite", "a.db", "a.p12", "a.pfx", "a.tar.gz", ".env.local", ".netrc", "private-words-allowed.txt",
                     ".git", "private-words.txt", "node_modules"):
            for one in (name, name.upper(), f"x/{name}", f"{name}/a.md"):
                self.refuses({one: "x\n"}, "belong")
        for name in ("config.toml", "Config.toml", "countries.bin", "countries.bin/a"):
            self.refuses({name: "x\n"}, "belong")
        for name in ("crates/a.pem", "crates/id_deploy", "crates/x/.ssh/a", "crates/owner-key"):
            self.refuses({name: "x\n"}, "belong")

    def test_what_passes(self):
        self.passes({name: "x\n" for name in ("crates/x/keying.rs", "crates/keys/a.rs", "web/help/keys.md", "x/config.toml", "x/countries.bin", "station.js", "idle.md", "environment", "db.rs",
                                          "web/state.ts", "web/types/worklet.d.ts", "package.json", "package-lock.json", "tsconfig.json", ".gitattributes")})

    def test_names_of_keys(self):
        for name in ("web/help/keys.txt", "web/help/Keys.md", "web/help/owner-keys.md", "web/keys.md", "docs/keys.md", "keys.md", "x/web/help/keys.md", "x/crates/key.rs", "Crates/key.rs", "web/help/keys.md/a"):
            self.refuses({name: "x\n"}, "belong")

    def test_the_header_of_a_private_key(self):
        begin, end = "-----BE" + "GIN ", "PRIVATE" + " KEY"
        for header in [f"{begin}{kind}{end}-----" for kind in ("", "RSA ", "EC ", "DSA ", "OPENSSH ", "ENCRYPTED ")] + [
            f"{begin}PGP {end} BLOCK-----", f"{begin[1:5]} {begin[5:]}SSH2 ENCRYPTED {end} ----", "PuTTY-User-" + "Key-File-3: ssh-ed25519",
        ]:
            for name in ("a.md", "crates/x/tests/a.rs", "web/help/keys.md"):
                said = self.refuses({name: f'x\n  "{header}\\n"\n'}, f"(?m)^{name}:2: .*private key")
                self.assertNotIn("BEGIN", said)
            for data in (gzip.compress(f"x\n{header}\n".encode()), b"\0\1\1\0" + header.encode("utf-16-le"), png((b"tEXt", b"Note\0" + header.encode()))):
                self.refuses({"a.bin": data}, "a.bin:.*private key")
        self.passes({"a.md": f"{begin}PUBLIC KEY-----\n{begin}CERTIFICATE-----\nyour private key\n"})

    def test_names_that_cannot_be_told(self):
        for name in (b"a\nb.md", b"a\xff.md"):
            root = self.tree({"a.md": "x\n"})
            with open(os.path.join(os.fsencode(root), name), "wb"):
                pass
            self.refuses(root, "name")


@unittest.skipUnless((TOOLS / "public-copy.sh").exists(), "the public copy has no public-copy.sh")
class PublicCopy(Trees):
    """The whole script, in a made-up repository."""
    PLANS = "docs/" + "superpowers"

    def copy(self, files, words=WORDS, env={}, change=lambda repo: None, who_made_it=(), allowed=None):
        work = self.folder()
        repo = work / "repo"
        files = {
            "AGENTS.md": "rules\n", ".gitignore": "/data\n", "scripts/radio.sh": "live=x\n", "tools/licenses.py": "#!/bin/sh\n",
            "tools/public-copy.sh": (TOOLS / "public-copy.sh").read_text(), "tools/private-words.py": PROGRAM.read_text(),
            f"{self.PLANS}/plan.md": "a plan, zebrafish\n", **files,
        }
        for name, text in files.items():
            (repo / name).parent.mkdir(parents=True, exist_ok=True)
            (repo / name).write_bytes(text.encode() if isinstance(text, str) else text)
            (repo / name).chmod(0o755)
        change(repo)
        who = {f"GIT_{a}_{b}": "made-up@receiver.example" for a in ("AUTHOR", "COMMITTER") for b in ("NAME", "EMAIL")}
        for command in (["init", "-q"], ["add", "-A"], ["commit", "-qm", "x"]):
            subprocess.run(["git", "-C", str(repo), *command], check=True, env={**os.environ, **who})
        (repo / "data").mkdir()
        (repo / "data/private-words.txt").write_text("".join(f"{word}\n" for word in words))
        if allowed:
            (repo / "data/private-words-allowed.txt").write_text(allowed)
        (work / "tmp").mkdir()
        done = subprocess.run([str(repo / "tools/public-copy.sh"), str(work / "out"), *who_made_it], capture_output=True, text=True,
                              env={**os.environ, **who, "TMPDIR": str(work / "tmp"), **env})
        self.assertEqual(sorted(os.listdir(work)), ["out", "repo", "tmp"], "something was left beside the copy")
        self.assertEqual(os.listdir(work / "tmp"), [])
        return done, work / "out"

    def refused(self, says, *given, **more):
        done, out = self.copy(*given, **more)
        self.assertNotEqual(done.returncode, 0, done.stdout)
        self.assertRegex(done.stderr, says)
        self.assertIn(f"{out} stays", done.stderr)
        self.assertFalse((out / ".git").exists())

    def test_a_clean_copy(self):
        text = f"https://{ADDRESS}\n"
        done, out = self.copy({"docs/install.md": text, "web/help/keys.md": "# Keys\n", "web/a.ts": "const a: number = 1;\n"})
        self.assertEqual((done.returncode, done.stderr), (0, ""))
        self.assertEqual((out / "docs/install.md").read_text(), text)
        self.assertFalse((out / self.PLANS).exists())
        self.assertFalse((out / "tools/public-copy.sh").exists())
        self.assertEqual(self.git(out, "rev-list", "--count", "HEAD"), "1\n")
        self.assertEqual(self.git(out, "status", "--porcelain"), "")
        self.assertEqual(set(os.listdir(out)), {".git", ".gitignore", "AGENTS.md", "docs", "scripts", "tools", "web"})
        self.assertTrue(os.access(out / "tools/licenses.py", os.X_OK))
        # Nothing is in the repository that is not in the commit.
        self.assertEqual(set(self.git(out, "cat-file", "--batch-all-objects", "--batch-check=%(objectname)").split()),
                         {line.split()[0] for line in self.git(out, "rev-list", "--objects", "--all").splitlines()})
        self.assertNotIn("made-up@receiver.example", self.git(out, "log", "-g", "--format=%an %ae %cn %ce %gn %ge"))

    def git(self, out, *command):
        env = {name: value for name, value in os.environ.items() if not name.startswith("GIT_")}
        return subprocess.run(["git", "-C", str(out), *command], capture_output=True, text=True, check=True, env=env).stdout

    def late(self, where):
        """The program, but it writes a word into every folder and document there once it has searched."""
        return f"""#!/usr/bin/env python3
import os, pathlib, subprocess, sys
done = subprocess.run([sys.executable, {str(PROGRAM)!r}, *sys.argv[1:]])
for folder, _, names in list(os.walk(os.getcwd().split("/out")[0] + "/out/{where}")):
    if not {{"git", ".git"}} & set(folder.split("/")):
        for name in [name for name in names if name.endswith(".md")] + ["late.md"]:
            pathlib.Path(folder, name).write_text("zebra" + "fish")
sys.exit(done.returncode)
"""

    def test_a_file_written_late_is_not_in_it(self):
        done, out = self.copy({"tools/private-words.py": self.late(".public-copy"), "a.md": "x\n"})
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(self.git(out, "ls-files", "*.md"), "AGENTS.md\na.md\n")
        self.assertEqual(self.git(out, "show", "HEAD:a.md"), "x\n")
        self.assertEqual((out / "a.md").read_text(), "x\n")
        self.assertEqual([str(p) for p in out.rglob("late.md")], [])
        self.refused("beside", {"tools/private-words.py": self.late("")})

    def test_names_with_tabs_stay_as_they_are(self):
        done, out = self.copy({"\ta\t\tb \t": "x\n", " c\\d ": "x\n", "-e": "x\n"})
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertLessEqual({"\ta\t\tb \t", " c\\d ", "-e"}, set(os.listdir(out)))
        self.assertEqual(self.git(out, "status", "--porcelain"), "")

    def test_contents_that_git_encodes_anew(self):
        attributes = "*.txt working-tree-encoding=UTF-16LE\n"
        for hidden in ("a zebrafish\n", "x\n"):
            files = {".gitattributes": attributes, "a.txt": hidden.encode("utf-16-le")}
            if hidden != "x\n":
                self.refused(r"a\.txt:1", files)
            else:
                done, out = self.copy(files)
                self.assertEqual(done.returncode, 0, done.stderr)
                self.assertEqual((out / "a.txt").read_bytes(), b"x\n")

    def test_settings_of_the_user_change_nothing(self):
        home = self.folder()
        hooks = home / "template/hooks"
        hooks.mkdir(parents=True)
        for name in ("pre-commit", "post-commit", "commit-msg", "reference-transaction", "post-index-change"):
            (hooks / name).write_text(f"#!/bin/sh\necho zebrafish >>{home}/ran\n")
            (hooks / name).chmod(0o755)
        (home / "message").write_text("zebrafish\n")
        (home / ".gitconfig").write_text(f"[init]\ntemplateDir = {home}/template\n[commit]\ngpgsign = true\ntemplate = {home}/message\n[gpg]\nprogram = /bin/false\n"
                                         f"[core]\nhooksPath = {hooks}\nautocrlf = true\n[user]\nname = Zebrafish\nemail = zebrafish@receiver.example\n")
        (home / ".config/git").mkdir(parents=True)
        (home / ".config/git/ignore").write_text("*.md\n")
        env = {"HOME": str(home), "XDG_CONFIG_HOME": str(home / ".config"), "GIT_DIR": str(home / "gone"), "GIT_INDEX_FILE": str(home / "index")}
        done, out = self.copy({"a.md": "x\r\n"}, env=env)
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertFalse((out / ".git/hooks").exists())
        self.assertFalse((home / "ran").exists(), "a hook of the user ran")
        self.assertEqual(self.git(out, "ls-files", "-s", "a.md").split()[1], hashlib.sha1(b"blob 3\0x\r\n").hexdigest())
        self.assertEqual((out / "a.md").read_bytes(), b"x\r\n")
        self.assertNotIn("gpgsig", self.git(out, "cat-file", "commit", "HEAD"))
        self.assertNotIn("ebrafish", self.git(out, "cat-file", "commit", "HEAD") + self.git(out, "log", "-g", "--format=%gn %ge"))

    def test_who_made_it_is_shown_and_searched(self):
        email = f"1+{OWNER}@users." + "noreply.git" + "hub.com"
        done, out = self.copy({}, who_made_it=(OWNER, email))
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertIn(f"{OWNER} <{email}>", done.stdout)
        self.assertEqual(self.git(out, "log", "--format=%an <%ae> %cn <%ce>"), f"{OWNER} <{email}> {OWNER} <{email}>\n")
        self.refused("author", {}, who_made_it=("Zebrafish", email))
        self.refused("author", {}, who_made_it=("x", "zebrafish@receiver.example"))

    def test_the_place_that_is_allowed(self):
        files = {"web/map-world.bin": world("Zebrafish")}
        self.refused("map-world", files)
        done, _ = self.copy(files, allowed="web/map-world.bin\tZebrafish\n")
        self.assertEqual(done.returncode, 0, done.stderr)
        self.refused("line 1", files, allowed="AGENTS.md\tZebrafish\n")

    def test_it_refuses_what_the_program_refuses(self):
        self.refused(r"x\.md:1", {"x.md": "zebrafish\n"})
        self.refused("belong", {"id_rsa": "x\n"})
        self.refused("link", {}, change=lambda repo: (repo / "a").symlink_to("AGENTS.md"))
        self.refused("line 2", {}, ["zebrafish", "a[[:space:]]"])

    def test_a_program_that_is_missing_or_ends_badly_is_no_clean_copy(self):
        self.refused("no copy was made", {}, change=lambda repo: (repo / "tools/private-words.py").unlink())
        self.refused("no copy was made", {"tools/private-words.py": "#!/bin/sh\nkill -9 $$\n"})
        self.refused("no copy was made", {"tools/licenses.py": "#!/bin/sh\nexit 3\n"})

    def test_a_full_disk_for_temporary_files(self):
        self.refused(r"x\.md:1", {"x.md": "zebrafish\n"}, env={"TMPDIR": "/dev/full"})
        self.assertEqual(self.copy({}, env={"TMPDIR": "/dev/full"})[0].returncode, 0)

    def test_it_says_what_still_points_at_what_was_left_out(self):
        done, _ = self.copy({"x.md": f"see {self.PLANS}/plan.md\n"})
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertRegex(done.stdout, r"still pointing[^\n]*\n\./x\.md:1")


if __name__ == "__main__":
    unittest.main()
