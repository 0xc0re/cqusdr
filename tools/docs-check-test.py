#!/usr/bin/env python3
"""Tests tools/docs-check.py on made-up trees."""
import importlib.util, os, pathlib, re, shutil, subprocess, sys, tempfile, unittest

sys.dont_write_bytecode = True
TOOLS = pathlib.Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("docs_check", TOOLS / "docs-check.py")
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)

PARTS = ["check", "check_dock"]


def made_up(**changes):
    """A small tree that passes, with some files replaced. None leaves a file out."""
    files = {
        "README.md": "# Radio\n\n[Install](docs/install.md), [what stays](docs/install.md#what-stays-and-for-how-long).\n",
        "docs/install.md": "# Install\n\n`--listen` says where.\n\n### The finer limits\n\n| Setting | Usual | What |\n| --- | --- | --- |\n"
        "| `listeners` | 100 | Pages |\n| `receivers_total`, `receivers_per_address` | 240, 24 | All |\n\n## What stays, and for how long\n",
        "docs/development.md": "# Work\n\n### The page checks\n\n| Name | What |\n| --- | --- |\n| `check` | a |\n| `check_dock` | b |\n\n## Next\n",
        "docs/features.md": "# Features\n\n| Level | Meaning |\n| --- | --- |\n| On air | Heard |\n\n| Mode | Implementation | Readiness | Evidence |\n| --- | --- | --- | --- |\n"
        "| PSK31 | Rust `psk` | On air | a contact |\n| QPSK31, 63 and 125; MT63-500 and 1000 | Rust `psk` | Samples | a file |\n"
        "| Morse, all at once (skimmer) | Rust `skim` | Simulated | ours |\n| FT8 | `jt9` | On air | many |\n| Captions | whisper | On air | a net |\n"
        "| FANET | `lorarx` | Simulated | ours |\n| Meteor | SatDump | Samples | a pass |\n| Pagers | None | Not built | |\n\n"
        "| Feature | Readiness | Evidence and gaps |\n| --- | --- | --- |\n| Chat | Tested | works |\n",
        "docs/decoders.md": "# Decoders\n\n## Implemented in Rust\n\n### Decoders\n\n**Text**\n\n| Decoder | Module |\n| --- | --- |\n| PSK31; QPSK31, 63 and 125 | `psk` |\n"
        "| MT63-1000 | `mt63` |\n\n**Many**\n\n| Decoder | Module |\n| --- | --- |\n| Morse, all at once | `skim` |\n\n## Others\n\n"
        "### What Rust does and what the program does\n\n| Decoder | Program |\n| --- | --- |\n| FT8 | `jt9` |\n| Captions | `whisper-server` |\n| FANET; Meteor | `lorarx` |\n\n"
        "### Where they come from\n\n| Program | For |\n| --- | --- |\n| [WSJT-X](https://receiver.example): `jt9` | FT8 |\n| `whisper-server` | Captions |\n"
        "| `lorarx` | FANET |\n| SatDump, run as `satellite-pictures` | Meteor |\n",
        "crates/server/src/args.rs": 'pub const HELP: &str = "\\\nUsage: radio [options]\n  --listen WHERE  where";\nmatch name {\n    "--listen" => {}\n}\n#[cfg(test)]\nmod tests { const A: &str = "--only-in-a-test"; }\n',
        "crates/server/src/default-config.toml": "# x\n[limits]\n# c\nlisteners = 100\nreceivers_total = 240\nreceivers_per_address = 24\n\n[links]\nsound = true\n",
        "crates/decoders/src/lib.rs": 'static A: DecoderInfo = text_mode("psk31", "PSK31", "a");\n'
        'static B: DecoderInfo =\n    text_mode("qpsk63", "QPSK63", "b");\nstatic C: DecoderInfo = DecoderInfo {\n    id: "cwskim",\n    name: "Morse, all at once",\n};\n'
        'static D: DecoderInfo = mt63("mt63_1000", "MT63-1000");\nstatic E: DecoderInfo = slot_mode(\n    "ft8",\n    "FT8",\n);\n'
        'static F: DecoderInfo = DecoderInfo {\n    id: "captions",\n    name: "Captions",\n};\nstatic OWN: [&DecoderInfo; 6] = [&A, &B, &C, &D, &E, &F];\n'
        'fn kind(id: &str) -> Option<Kind> {\n    match id {\n        "ft8" => Some(Kind::Ft8),\n        _ => None,\n    }\n}\n',
        "crates/decoders/src/outside/mod.rs": 'pub static ALL: [Outside; 2] = [\n    Outside {\n        info: info(\n            "fanet",\n            "FANET",\n        ),\n        program: "lorarx",\n    },\n'
        '    Outside {\n        info: info("meteor", "Meteor"),\n        program: satellite::PROGRAM,\n    },\n];\n',
        "crates/decoders/src/outside/satellite.rs": 'pub const PROGRAM: &str = "satellite-pictures";\n',
        "crates/decoders/src/wsjt/mod.rs": 'impl Default for Programs {\n    fn default() -> Self {\n        Self { jt9: "jt9".into() }\n    }\n}\n',
        "tools/page-check.sh": f"parts=({' '.join(PARTS)})\n",
        ".github/workflows/check.yml": f"    strategy:\n      matrix:\n        part: [{', '.join(PARTS)}]\n",
    }
    files.update(changes)
    root = pathlib.Path(tempfile.mkdtemp())
    for name, text in files.items():
        if text is not None:
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            (root / name).write_text(text)
    return root


class Trees(unittest.TestCase):
    def tree(self, **changes):
        root = made_up(**{name.replace("__", "/"): text for name, text in changes.items()})
        self.addCleanup(shutil.rmtree, root)
        return root

    def changed(self, name, old, new):
        root = self.tree()
        text = (root / name).read_text()
        self.assertIn(old, text)
        (root / name).write_text(text.replace(old, new))
        return root

    def readme(self, text):
        return check.links(self.tree(**{"README.md": text}))


class Modules(Trees):
    def test_names_that_changed(self):
        files = {"web__state.ts": "", "web__main.js": "// as web/state.js has it\n", "tools__a.py": '"web/state.ts, web/main.js, x/web/state.js.md"\n'}
        found = check.modules(self.tree(**files, **{"README.md": "# Radio\n\n`web/state.js` and `web/main.ts`\n", "CHANGELOG.md": "`web/state.js`\n"}))
        self.assertEqual(sorted(line.split(" names")[0] for line in found), ["FAIL README.md:3", "FAIL README.md:3", "FAIL tools/a.py:1", "FAIL web/main.js:1"])

    def test_names_of_nothing(self):
        self.assertEqual(check.modules(self.tree(**{"web__main.ts": "", "README.md": "`web/other.js`, `/main.js`, `main.js`, `web/main.ts`\n"})), [])


class Whole(Trees):
    def run_it(self, root):
        return subprocess.run([sys.executable, str(TOOLS / "docs-check.py"), str(root)], capture_output=True, text=True)

    def test_a_tree_without_mockups_passes(self):
        done = self.run_it(self.tree())
        self.assertEqual((done.returncode, done.stdout, done.stderr), (0, "", ""))

    def test_a_finding_fails_with_file_and_line(self):
        done = self.run_it(self.tree(**{"README.md": "# R\n\n[x](gone.md)\n"}))
        self.assertEqual(done.returncode, 1)
        self.assertRegex(done.stdout, r"^FAIL README\.md:3 .*gone\.md")

    def test_missing_sources_are_findings_and_not_tracebacks(self):
        done = self.run_it(self.tree(**{"tools__page-check.sh": None, "crates__server__src__args.rs": None}))
        self.assertEqual((done.returncode, done.stderr), (1, ""))
        self.assertIn("args.rs", done.stdout)
        self.assertIn("page-check.sh", done.stdout)


class Links(Trees):
    def test_dead_file(self):
        self.assertEqual(len(self.readme("[a](docs/gone.md)\n")), 1)

    def test_dead_anchor(self):
        found = self.readme("# R\n\n[a](docs/install.md#gone) [b](#r) [c](#no)\n")
        self.assertEqual(len(found), 2, found)

    def test_anchors_as_github_makes_them(self):
        headings = [
            ("## What stays, and for how long", "what-stays-and-for-how-long"),
            ("## The `--listen` flag, \"quoted\" and “curly”", "the---listen-flag-quoted-and-curly"),
            ("## `a_b` and <x> in `<y>`", "a_b-and--in-y"),
            ("## _Very_ **bold** [link](https://receiver.example) ##", "very-bold-link"),
            ("## Twice", "twice"),
            ("## Twice", "twice-1"),
            ("## Größe: 3.5 MHz & more (RDS)", "größe-35-mhz--more-rds"),
        ]
        text = "\n\n".join(h for h, _ in headings) + "\n\n" + " ".join(f"[a](#{a})" for _, a in headings) + "\n"
        self.assertEqual(self.readme(text), [])

    def test_code_is_no_link(self):
        for text in [
            "```\n[a](gone.md)\n```\n",
            "~~~~ sh\n```\n[a](gone.md)\n~~~~\n",
            "1. Step:\n\n   ```sh\n   [a](gone.md)\n   ```\n",
            "Text.\n\n    [a](gone.md)\n\n    [b](gone.md)\n",
            "- item\n\n      [a](gone.md)\n",
            "Write `[a](gone.md)` or ``[`b`](gone.md)``.\n",
        ]:
            self.assertEqual(self.readme(text), [], text)

    def test_what_is_a_link_beside_code(self):
        for text in [
            "```\ncode\n```\n[a](gone.md)\n",
            "- item\n\n    [a](gone.md)\n",
            "1. item\n\n   more\n\n   - deeper\n\n     [a](gone.md)\n",
            "Text\n    [a](gone.md)\n",
            "[`code`](gone.md)\n",
            "[name]: gone.md\n",
        ]:
            self.assertEqual(len(self.readme(text)), 1, text)

    def test_outside_addresses_are_left_alone(self):
        self.assertEqual(self.readme("[a](https://receiver.example/x#y) [b](mailto:a@receiver.example)\n"), [])

    def test_help_opens_pages_of_the_app_and_nothing_else_does(self):
        topic = "[Radios](settings:radios), [chat](chat.md), [gone](gone.md)\n"
        found = check.links(self.tree(**{"web__help__a.md": topic, "web__help__chat.md": "# Chat\n"}))
        self.assertEqual(len(found), 1, found)
        self.assertRegex(found[0], r"^FAIL web/help/a\.md:1 .*gone\.md")
        found = self.readme("[Radios](settings:radios)\n")
        self.assertEqual(len(found), 1, found)
        self.assertIn("settings:radios", found[0])

    def test_spaces_and_titles_around_a_target(self):
        for text in ("[b]( gone.md )", "[b](gone.md )", "[b](<gone.md> )", '[b](gone.md "a (b) c" )', "[b](gone.md 'c')", "[b]( gone.md (c) )"):
            self.assertEqual(len(self.readme(text + "\n")), 1, text)
            self.assertEqual(self.readme(text.replace("gone", "docs/install") + "\n"), [], text)

    def test_a_name_that_is_defined_nowhere(self):
        for text in ("[a][nowhere]", "[nowhere][]", "[`a`][nowhere]", "![a][nowhere]", "[a][`no`]\n\n[`yes`]: README.md", "[a][nowhere]\n\n```\n[nowhere]: README.md\n```"):
            found = self.readme(f"# R\n\n{text}\n")
            self.assertEqual(len(found), 1, (text, found))
            self.assertRegex(found[0], r"^FAIL README\.md:3 ")
        for text in ("[a][Some  Where]", "[some where][]", "`x[a][nowhere]`", "a[^1][^2]", "- [ ] [a](README.md)"):
            self.assertEqual(self.readme(f"{text}\n\n[some where]: README.md\n"), [], text)

    @unittest.skipIf(os.geteuid() == 0, "root can read every file")
    def test_a_document_that_cannot_be_read(self):
        for repository in (False, True):
            root = self.tree(**{"web__help__a.md": "x\n"})
            if repository:
                subprocess.run(["git", "init", "-q", str(root)], check=True)
                subprocess.run(["git", "-C", str(root), "add", "."], check=True)
            for name in ("README.md", "web/help"):
                mode = (root / name).stat().st_mode
                (root / name).chmod(0)
                found = check.links(root)
                (root / name).chmod(mode)
                self.assertEqual(len(found), 1, (repository, name, found))
                self.assertRegex(found[0], rf"^FAIL {name}\S*:1 .*read")
            self.assertEqual(check.links(root), [])

    def test_a_document_that_is_not_utf8_or_a_dead_link(self):
        root = self.tree()
        (root / "x.md").write_bytes(b"\xff\n")
        (root / "y.md").symlink_to("gone")
        found = check.links(root)
        self.assertEqual([line.split(":")[0] for line in found], ["FAIL x.md", "FAIL y.md"], found)

    def test_no_document_at_all(self):
        root = pathlib.Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, root)
        (root / "a.txt").write_text("x\n")
        self.assertEqual(len(check.links(root)), 1)

    def test_only_what_git_tracks_is_there(self):
        root = self.tree(**{"README.md": "[a](docs/new.md)\n", "docs__new.md": "# New\n"})
        subprocess.run(["git", "init", "-q", str(root)], check=True)
        subprocess.run(["git", "-C", str(root), "add", "README.md"], check=True)
        self.assertEqual(len(check.links(root)), 1)


class Flags(Trees):
    def test_a_flag_in_no_guide(self):
        root = self.changed("docs/install.md", "`--listen` says where.", "Nothing.")
        found = check.flags(root)
        self.assertEqual(len(found), 1, found)
        self.assertRegex(found[0], r"^FAIL crates/server/src/args\.rs:5 .*--listen")

    def test_the_other_guide_counts(self):
        root = self.changed("docs/install.md", "`--listen` says where.", "Nothing.")
        (root / "docs/bands-and-radios.md").write_text("Use --listen.\n")
        self.assertEqual(check.flags(root), [])

    def test_inside_a_longer_word_does_not_count(self):
        for longer in ["--listen-on", "---listen", "x--listen", "--listen_x"]:
            root = self.changed("docs/install.md", "`--listen`", f"`{longer}`")
            self.assertEqual(len(check.flags(root)), 1, longer)


    def test_an_option_only_in_the_help(self):
        root = self.changed("crates/server/src/args.rs", 'where";', 'where\n  --version  which\n  one---two";')
        found = check.flags(root)
        self.assertEqual(len(found), 1, found)
        self.assertRegex(found[0], r"^FAIL crates/server/src/args\.rs:4 .*--version")

    def test_help_that_cannot_be_read(self):
        found = check.flags(self.changed("crates/server/src/args.rs", "const HELP", "const OTHER"))
        self.assertEqual(len(found), 1, found)
        self.assertIn("help", found[0])


class Limits(Trees):
    def test_a_default_that_differs(self):
        found = check.limits(self.changed("docs/install.md", "240, 24", "240, 25"))
        self.assertEqual(len(found), 1, found)
        self.assertRegex(found[0], r"^FAIL docs/install\.md:\d+ .*receivers_per_address.*25.*24")

    def test_a_limit_missing_from_either_side(self):
        self.assertEqual(len(check.limits(self.changed("docs/install.md", "| `listeners` | 100 | Pages |\n", ""))), 1)
        self.assertEqual(len(check.limits(self.changed("crates/server/src/default-config.toml", "listeners = 100\n", ""))), 1)


class PageChecks(Trees):
    def test_each_list_is_named_when_it_lacks_a_check(self):
        for name, old in [
            (".github/workflows/check.yml", ", check_dock"),
            ("tools/page-check.sh", " check_dock"),
            ("docs/development.md", "| `check_dock` | b |\n"),
        ]:
            found = check.page_checks(self.changed(name, old, ""))
            self.assertEqual(len(found), 1, found)
            self.assertRegex(found[0], rf"^FAIL {name}:\d+ .*check_dock")


class Decoders(Trees):
    def one(self, file, old, new, *said):
        """One change makes one finding, which says all of this."""
        found = check.decoders(self.changed(file, old, new))
        self.assertEqual(len(found), 1, (old, new, found))
        for words in said:
            self.assertIn(words, found[0])

    def test_a_decoder_without_a_row_in_features(self):
        for old, new, name in [
            ("| PSK31 | Rust", "| Something | Rust", '"PSK31"'),
            ("QPSK31, 63 and 125", "QPSK31 and 125", "QPSK63"),
            ("MT63-500 and 1000", "MT63-500", "MT63-1000"),
            ("Morse, all at once (skimmer)", "Morse (all at once)", "Morse, all at once"),
            ("| FANET |", "| LoRa |", "FANET"),
            ("| FT8 |", "| FT8 and more |", "FT8"),
            ("| Captions |", "| Words (Captions) |", "Captions"),
        ]:
            self.one("docs/features.md", old, new, name, "docs/features.md", "FAIL crates/decoders/src/")

    def test_only_the_first_cell_of_a_mode_table_counts(self):
        self.one("docs/features.md", "| PSK31 | Rust `psk` | On air | a contact |", "| Other | Rust `psk` | On air | unlike PSK31 |", "PSK31")
        self.one("docs/features.md", "| PSK31 | Rust `psk` | On air | a contact |\n", "", "PSK31")
        self.one("docs/features.md", "| PSK31 | Rust `psk` | On air | a contact |", "| PSK31 | Rust `psk` | Not built | |", "PSK31")
        root = self.changed("docs/features.md", "| PSK31 | Rust `psk` | On air | a contact |\n", "")
        (root / "docs/features.md").write_text((root / "docs/features.md").read_text() + "| PSK31 | Tested | a feature |\n")
        self.assertEqual(len(check.decoders(root)), 1)

    def test_a_longer_name_is_another_mode(self):
        self.one("docs/features.md", "| PSK31 |", "| PSK31, all at once |", '"PSK31"')

    def test_readiness_is_one_of_the_levels(self):
        for old, new in [("Rust `psk` | On air", "Rust `psk` | Proven"), ("Rust `psk` | On air", "Rust `psk` | On air, Samples"),
                         ("Rust `psk` | On air", "Rust `psk` | "), ("| Chat | Tested", "| Chat | Works")]:
            self.one("docs/features.md", old, new, "FAIL docs/features.md:", "readiness level")

    def test_a_row_without_evidence_or_with_too_few_cells(self):
        self.one("docs/features.md", "| On air | a contact |", "| On air | |", "PSK31", "no evidence")
        found = check.decoders(self.changed("docs/features.md", "| Chat | Tested | works |", "| Chat | Tested |"))
        self.assertEqual(len(found), 1, found)
        self.assertRegex(found[0], r"^FAIL docs/features\.md:20 2 cells under 3")

    def test_who_does_the_work_is_said_rightly(self):
        self.one("docs/features.md", "| FT8 | `jt9`", "| FT8 | Rust `wsjt`", '"FT8" is a program')
        self.one("docs/features.md", "| Captions | whisper", "| Captions | Rust `speech`", '"Captions" is a program')
        self.one("docs/features.md", "| PSK31 | Rust `psk`", "| PSK31 | fldigi", '"PSK31" is Rust')

    def test_a_decoder_missing_from_its_list(self):
        for old, new, name in [
            ("PSK31; QPSK31, 63 and 125", "QPSK31, 63 and 125", '"PSK31"'),
            ("PSK31; QPSK31, 63 and 125", "PSK31; QPSK31 and 125", "QPSK63"),
            ("| Morse, all at once |", "| Morse |", "Morse, all at once"),
            ("| FT8 | `jt9` |", "| FT4 | `jt9` |", "FT8"),
            ("| Captions | `whisper-server` |", "| Words | `whisper-server` |", "Captions"),
            ("FANET; Meteor", "Meteor", "FANET"),
        ]:
            self.one("docs/decoders.md", old, new, name, "docs/decoders.md")

    def test_a_decoder_on_the_list_of_the_other_kind(self):
        self.one("docs/decoders.md", "| MT63-1000 | `mt63` |", "| MT63-1000; FT8 | `mt63` |", 'FAIL docs/decoders.md:12 the decoder "FT8" does not belong')
        self.one("docs/decoders.md", "| FT8 | `jt9` |", "| FT8; PSK31 | `jt9` |", '"PSK31" does not belong')

    def test_a_program_missing_from_the_sources(self):
        self.one("docs/decoders.md", "| `lorarx` | FANET |", "| lorarx | FANET |", "program lorarx", "outside/mod.rs:7")
        self.one("docs/decoders.md", "`satellite-pictures`", "`satdump`", "program satellite-pictures")
        self.one("docs/decoders.md", "receiver.example): `jt9`", "receiver.example)", "program jt9", "wsjt/mod.rs:3")
        self.one("docs/decoders.md", "| `whisper-server` | Captions |\n| `lorarx`", "| `lorarx`", "program whisper-server")

    def test_a_list_that_is_gone(self):
        for heading in ("### Decoders", "### What Rust does and what the program does", "### Where they come from"):
            self.one("docs/decoders.md", heading, "### Else", heading.strip("# "))

    def test_sources_that_cannot_be_read_in_full(self):
        self.one("crates/decoders/src/lib.rs", "[&DecoderInfo; 6]", "[&DecoderInfo; 7]", "read 6 decoders")
        self.one("crates/decoders/src/outside/satellite.rs", "PROGRAM", "OTHER", "satellite::PROGRAM")
        self.one("crates/decoders/src/wsjt/mod.rs", "Default for", "Other for", "Default for Programs")
        self.assertIn("kind() names no decoder", "".join(check.decoders(self.changed("crates/decoders/src/lib.rs", "fn kind(", "fn sort("))))
        self.assertIn("read 1 programs", "".join(check.decoders(self.changed("crates/decoders/src/outside/mod.rs", 'program: "lorarx"', 'started: "lorarx"'))))

    def test_documents_that_are_gone(self):
        for name in ("docs/features.md", "docs/decoders.md"):
            root = self.tree()
            (root / name).unlink()
            self.assertEqual(check.decoders(root), [f"FAIL {name}:1 is not there"])


if __name__ == "__main__":
    unittest.main()
