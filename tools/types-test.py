#!/usr/bin/env python3
"""Tests tools/types.sh, tools/node.sh, tools/ts-same.py and tools/types-seen.py on a made-up page. It needs Node, but builds nothing."""
import json, os, pathlib, re, shutil, subprocess, sys, tempfile, unittest

TOOLS = pathlib.Path(__file__).resolve().parent
ROOT = TOOLS.parent
COUNTS = "tools/casts.txt"


class Page(unittest.TestCase):
    """A small repository with our tools and TypeScript in it."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = pathlib.Path(folder.name).resolve()
        for name in ("tools/types.sh", "tools/types.js", "tools/node.sh", "tools/ts-same.py", "tools/page-ids.py", "package.json", "tsconfig.json",
                     "web/types/tsconfig.json", "web/types/worklet.d.ts", "web/types/outside.d.ts", "web/types/units.d.ts"):
            (self.root / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT / name, self.root / name)
        (self.root / "node_modules").symlink_to(ROOT / "node_modules")
        self.write("web/index.html", '<div id="scope"><input id="vol"><svg id="mark"><path id="line"/></svg></div>\n')
        self.write("web/main.ts", "import './a.js';\nexport {};\n")
        self.write("web/mixer-worklet.ts", "registerProcessor('mixer', class extends AudioWorkletProcessor { process(): boolean { return true; } });\n")
        self.write("web/a.ts", "export function a(): number { return 1; }\n")

    def write(self, name, text):
        (self.root / name).parent.mkdir(parents=True, exist_ok=True)
        (self.root / name).write_text(text)

    def run_it(self, *command, env=None):
        done = subprocess.run([str(self.root / command[0]), *command[1:]], capture_output=True, text=True, env=env)
        return done.returncode, done.stdout + done.stderr

    def types(self, good, *given):
        code, said = self.run_it("tools/types.sh", *given)
        self.assertEqual(code == 0, good, said)
        return said

    def counts(self):
        return dict(line.split() for line in (self.root / COUNTS).read_text().splitlines() if line[0] != "#")


class Seen(Page):
    """What was said in tests, held against the types."""

    def setUp(self):
        super().setUp()
        for name in ("tools/types-seen.py", "web/protocol-types.ts"):
            shutil.copy2(ROOT / name, self.root / name)

    def held(self, good, *messages):
        for n, message in enumerate(messages):
            self.write(f"seen-{n}.txt", message + "\n")
        code, said = self.run_it("tools/types-seen.py", *(str(self.root / f"seen-{n}.txt") for n in range(len(messages))))
        self.assertEqual(code == 0, good, said)
        return said

    def test_what_fits_passes_from_several_files(self):
        said = self.held(True, 'ServerMsg\t{"type": "listeners", "count": 3}', 'ClientMsg\t{"type": "close", "id": 1}')
        self.assertIn("2 different messages", said)

    def test_what_differs_is_named_once(self):
        wrong = "\n".join(f'ServerMsg\t{json.dumps({"type": "listeners", "many": n, "more": [n] * n})}' for n in (0, 1))
        said = self.held(False, wrong)
        self.assertIn("ServerMsg “listeners”: error TS", said)
        self.assertIn("(2 times)", said)
        self.assertIn("ClientMsg “seek”", self.held(False, 'ClientMsg\t{"type": "seek"}'))
        self.assertIn("Api['GET /api/themes']['answer']", self.held(False, "Api['GET /api/themes']['answer']\t[{}]"))

    def test_nothing_seen_is_no_success(self):
        self.held(False, "")


class Types(Page):
    def setUp(self):
        super().setUp()
        shutil.copy2(ROOT / "web/protocol-types.ts", self.root / "web/protocol-types.ts")  # has hertz

    def test_it_is_content_and_short(self):
        self.types(True)
        self.assertEqual(self.types(True, "--check").count("\n"), 1)

    def test_errors_have_file_and_line(self):
        self.write("web/a.ts", "export function a(): number {\n  const all: number[] = [];\n  return all[0];\n}\n")
        self.assertIn("web/a.ts:3:3: TS2322: ", self.types(False))

    def test_many_errors_stay_short(self):
        self.write("web/a.ts", "".join(f"export const a{n}: number = 'x';\n" for n in range(200)))
        said = self.types(False)
        self.assertIn("and 160 more", said)
        self.assertLess(said.count("\n"), 50)

    def test_units_cant_be_mixed(self):
        self.write("web/a.ts", "export function a(): void {}\nexport const lo: Khz = 7000, hz: Hz = lo * 1000, now: ClockMs = performance.now(), then: SignalMs = Date.now();\n")
        self.types(True)
        for given, wanted in ("Khz", "Hz"), ("Hz", "Khz"), ("ClockMs", "SignalMs"), ("SignalMs", "ClockMs"):
            with self.subTest(given):
                self.write("web/a.ts", f"export function a(): void {{}}\nexport const b = (c: {given}): {wanted} => c;\n")
                self.assertIn(f"Type '{given}' is not assignable to type '{wanted}'", self.types(False))

    def test_the_elements_are_those_of_the_page(self):
        line = "export function a(): void {}\nexport const b = (id: keyof PageElements) => document.getElementById(id);\nb(%s);\n"
        self.write("web/a.ts", line % "'vol'")
        self.types(True)
        table = (self.root / "web/types/elements.d.ts").read_text()
        for one in "scope: HTMLElementTagNameMap['div']", "vol: HTMLElementTagNameMap['input']", "mark: SVGElementTagNameMap['svg']", "line: SVGElementTagNameMap['path']":
            self.assertIn(one, table)
        self.write("web/a.ts", line % "'volume'")
        self.assertIn("web/a.ts:3:3: TS2345", self.types(False))
        self.write("web/index.html", '<input id="volume">\n')
        self.assertIn("elements.d.ts is out of date", self.types(False, "--check"))
        self.types(True)
        self.types(True, "--check")
        self.write("web/index.html", '<input id="volume"><i id="volume"></i>\n')
        self.assertIn("more than one element called volume", self.types(False))

    def test_what_is_refused(self):
        for text, says in (
            ("import { b } from './b';\nb();", "TS"),                       # a browser needs the whole name
            ("import { b } from './b.ts';\nb();", "TS"),
            ("import { B } from './b.js';\nlet c: B | null = null;", "TS"),  # would be loaded, as nothing says that it is a type
            ("import { type B } from './b.js';\nlet c: B | null = null;", "only for its types"),
            ("import {\n  type B, // the first\n  type B as C,\n} from './b.js';\nlet c: B | C | null = null;", "only for its types"),
            ("export { type B } from './b.js';", "only for its types"),
            ("enum A { B }", "TS1294"),
            ("const a: string = JSON.parse('1');", "TS2322: Type 'unknown'"),
            ("fetch('/').then((r) => r.json()).then((a) => a.b);", "unknown"),
            ("sampleRate;", "TS"),
            ("let a: any;", "`any`"),
            ("const a = [] as any[];", "`any`"),
            ("// @ts-ignore\nlet a: string = 1;", "@ts-ignore"),
            ("// @ts-nocheck\nlet a: string = 1;", "@ts-nocheck"),
        ):
            with self.subTest(text):
                self.write("web/b.ts", "export function b(): void {}\nexport interface B { c: 1 }\n")
                self.write("web/a.ts", f"{text}\nexport function z(): void {{}}\n")
                self.assertRegex(self.types(False), r"web/a\.ts:\d+:\d+: .*" + re.escape(says))

    def test_no_module_is_javascript(self):
        for name in "old.js", "old.mjs":
            self.write(f"web/{name}", "export const a = 1;\n")
            self.assertIn(f"web/{name}:1:1: a module of the page is TypeScript: call it old.ts", self.types(False))
            (self.root / f"web/{name}").unlink()
        self.types(True)

    def test_any_that_nobody_wrote_is_refused(self):
        for text, where in (
            ("const a = history.state;", "1:11"),
            ("const a: string = history.state?.b?.c;", "1:19"),
            ("const a = history.state as string, b = a.length, c = [history.state];", "1:55"),
            ("new MessageChannel().port1.onmessage = ({ data }) => { data.b(); };", "1:56"),
            ("const a = new Map(), b = a.get(1);", "1:26"),
            ("export const a = Promise.reject(1).catch((e) => e);", "1:49"),
            ("const a = Reflect.get({}, 'a');", "1:11"),
        ):
            with self.subTest(text):
                self.write("web/a.ts", f"{text}\nexport function z(): void {{}}\n")
                said = self.types(False)
                self.assertIn(f"web/a.ts:{where}: this is `any` though nobody wrote it", said)

    def test_any_that_is_unknown_at_once_passes(self):
        self.write("web/a.ts", """export function a(): void {
  const b: unknown = history.state, c = history.state as string, seen = new Map<string, number>();
  let d;
  if (c) d = 1; else d = 'x';
  const e: Map<string, number> = new Map(), all: unknown = JSON.parse('[]');
  if (Array.isArray(all) && typeof all[0] === 'string') console.log(b, d, e, seen, all[0].length);
}
""")
        self.types(True)

    def test_types_may_come_along(self):
        self.write("web/b.ts", "export function b(): void {}\nexport interface B { c: 1 }\nexport const type = 1;\n")
        self.write("web/a.ts", "import { b, type B } from './b.js';\nimport type { B as C } from './b.js';\nimport { type as d } from './b.js';\nimport './main.js';\nexport type { B } from './b.js';\nexport function a(e: B | C): void { b(); d; e; }\n")
        self.types(True)

    def test_the_audio_thread_has_globals_of_its_own(self):
        mixer = "registerProcessor('mixer', class extends AudioWorkletProcessor {\n  process(): boolean { return %s; }\n});\n"
        self.write("web/mixer-worklet.ts", mixer % "sampleRate > 1")
        self.types(True)
        self.write("web/mixer-worklet.ts", mixer % "document.hidden")
        self.assertIn("web/mixer-worklet.ts:2:", self.types(False))

    def test_a_file_of_types_only(self):
        self.write("web/messages.ts", "// Made by a test.\nexport type A = { kind: 'a', b?: Array<unknown> };\n")
        self.write("web/a.ts", "import type { A } from './messages.js';\nexport function a(): A { return { kind: 'a' }; }\n")
        self.types(True)

    def test_casts_are_counted(self):
        self.write("web/a.ts", """export function a(b: string | null, all: string[]): void {
  const c = b as string, d = b!, e = all[0]!.length, f = { a: 1 } as const, g = !b, h = b != c;
  // @ts-expect-error
  const i: number = 'as any!';
  let j!: string; // as any
  const any = 1, k = [any, f, g, h, i, d, e, () => j] satisfies unknown[];
}
import * as as from './main.js';
export { as as b };
""")
        self.types(True)
        self.assertEqual(self.counts()["web/a.ts"], "5")
        listed = self.types(True, "--list", "web/a.ts").splitlines()
        self.assertEqual([re.match(r"web/a\.ts:(\d+):", line)[1] for line in listed], ["2", "2", "2", "3", "5"])

    def test_the_count_only_goes_down(self):
        two = "export function a(b?: number): number { return b! + b!; }\n"
        self.types(True)
        self.write("web/a.ts", two)
        self.assertIn("web/a.ts:1:", self.types(False))
        self.assertEqual(self.counts()["web/a.ts"], "0")
        # A new file brings its own.
        self.write("web/a.ts", "export function a(): void {}\n")
        self.write("web/b.ts", two)
        self.assertIn("out of date", self.types(False, "--check"))
        self.assertNotIn("web/b.ts", self.counts())
        self.types(True)
        self.assertEqual(self.counts()["web/b.ts"], "2")
        # What moves from one file to another is no more than before.
        self.write("web/a.ts", two)
        self.write("web/b.ts", "")
        self.types(True)
        self.write("web/a.ts", two.replace("b! +", "1 +"))
        self.assertIn("out of date", self.types(False, "--check"))
        self.types(True)
        self.write("web/a.ts", two)
        self.types(False)

    def test_a_merge_leaves_the_lower_count(self):
        self.write("web/a.ts", "export function a(b?: number): number { return b!; }\n")
        self.write(COUNTS, "web/a.ts 3\nweb/types/x.d.ts 0\nweb/a.ts 0\n")
        self.types(False)
        self.write(COUNTS, "web/a.ts 3\nweb/a.ts 1\n")
        self.types(True)
        self.assertEqual((self.root / COUNTS).read_text().count("web/a.ts"), 1)

    def test_what_is_missing_is_said(self):
        nothing = {"PATH": "/usr/bin:/bin", "HOME": str(self.root), "NVM_DIR": str(self.root / "none")}
        if not shutil.which("node", path=nothing["PATH"]):
            code, said = self.run_it("tools/types.sh", env=nothing)
            self.assertEqual(code, 1, said)
            self.assertRegex(said, r"^FAIL .*needs Node 26 or newer.*nvm install 26\n$")
        old = self.root / "old"
        old.mkdir()
        (old / "node").write_text("#!/bin/sh\necho v18.1.0\n")
        (old / "node").chmod(0o755)
        code, said = self.run_it("tools/types.sh", env={**nothing, "PATH": f"{old}:{nothing['PATH']}"})
        if not shutil.which("node", path=nothing["PATH"]):
            self.assertRegex(said, r"needs Node 26 or newer.* v18\.1\.0 at .*/old/node\.")
        (self.root / "node_modules").unlink()
        code, said = self.run_it("tools/types.sh")
        self.assertEqual(code, 1, said)
        self.assertRegex(said, r"^FAIL .*TypeScript \d+\.\d+\.\d+ in .*there is none.*npm ci --ignore-scripts\n$")


class Same(Page):
    """The page is not built here. In its place stands a copy without types, by Node, which does it like the build."""

    def setUp(self):
        super().setUp()
        for name in "main", "mixer-worklet":  # those that don't matter here are as they were
            (self.root / f"web/{name}.ts").rename(self.root / f"web/{name}.js")

    def same(self, good, old, new, name="a"):
        shutil.rmtree(self.root / ".git", ignore_errors=True)
        self.write("tools/page.sh", "#!/bin/sh\n" f"echo {self.root}/made\n")
        (self.root / "tools/page.sh").chmod(0o755)
        for left in (self.root / "web").glob(f"{name}.*"):
            left.unlink()
        self.write(f"web/{name}.js", old)
        for command in (["init", "-q"], ["add", "web"], ["-c", "user.name=x", "-c", "user.email=x@receiver.example", "commit", "-qm", "x"]):
            subprocess.run(["git", "-C", str(self.root), *command], check=True)
        (self.root / f"web/{name}.js").unlink()
        self.write(f"web/{name}.ts", new)
        self.write("strip.js", "import { stripTypeScriptTypes as strip } from 'node:module';\nimport { readFileSync } from 'node:fs';\nprocess.stdout.write(strip(readFileSync(process.argv[2], 'utf8')));\n")
        made = subprocess.run([str(self.root / "tools/node.sh"), "strip.js", f"web/{name}.ts"], check=True, capture_output=True, text=True)
        self.write(f"made/{name}.js", made.stdout)
        code, said = self.run_it("tools/ts-same.py", "HEAD")
        self.assertEqual(code == 0, good, f"{old}\n{new}\n{said}")
        return said

    def test_types_make_no_difference(self):
        for old, new in (
            ("const a = 1;", "const a: number = 1;"),
            ("import { b } from './b.js';\nb();", "import { b, type C } from './b.js';\nimport type { D } from './d.js';\ninterface E { c: C & D }\nb();"),
            ("import { b } from './b.js';", "import { type C, b } from './b.js';"),
            ("export const a = (b, c = {}) => b + c.d;", "export const a = <T extends { d: number }>(b: number, c: T = {} as T): number =>\n  b + c.d;"),
            ("class A { b; #c = 1; d() { return this.#c } }", "class A<T> { b?: T; readonly #c: number = 1; private d(): number { return this.#c } }"),
            ("a = b\nc = d", "a = b as string\nc = d!"),
            ("let a = `x ${b} : y`;", "let a: string = `x ${b as string} : y`;"),
            ("f(/ a: 'b/g, a / b / c);", "f(/ a: 'b/g, a! / b / c);"),
            ("if (a) b(); else c();", "if (a) b(); // why\nelse c();"),
            ("/* one */ a(); // two", "a();\n/** one, and a comment that moved */"),
            ("/** @param {string} a */ function f(a) {}", "/** Better words. */ function f(a: string): void {}"),
            ("const é = 'ü', a = é;", "const é: string = 'ü', a: string = é;"),
        ):
            self.same(True, old, new)

    def test_everything_else_does(self):
        for old, new in (
            ("a = b + c;", "a = b - c;"),
            ("a = b && c;", "a = b || c;"),
            ("a = !b;", "a = b;"),
            ("a++;", "a--;"),
            ("let a = 1;", "const a = 1;"),
            ("a = 'x  y';", "a = 'x y';"),
            ("a = `x\n${b}  `;", "a = `x\n${b} `;"),
            ("a = /b  c/;", "a = /b c/;"),
            ("a = /b/;", "a = /b/g;"),
            ("a = 'b';", 'a = "b";'),
            ("a(b, c);", "a(c, b);"),
            ("a?.b;", "a.b;"),
            ("a ?? b;", "a || b;"),
            ("a - (b - c);", "a - b - c;"),
            ("async () => a;", "() => a;"),
            ("for (;a;) b();", "for (a;;) b();"),
            ("for (a of b) c();", "for (a in b) c();"),
            ("if (a) b();", "if (a); b();"),
            ("function f() { return a }", "function f() { return\na }"),
            ("a = b\n(c).d()", "a = b as string\n(c).d()"),       # what was one call becomes two statements
            ("class A { }", "class A { b?: string }"),               # a field that wasn't there
            ("class A { static b = 1 }", "class A { b = 1 }"),
            ("a([b,,]);", "a([b,]);"),
            ("b();", "import { type C } from './c.js';\nb();"),      # still loads the file; `import type` doesn't
            ("a(); b();", "a();"),
            ("a();", "a(); b();"),
            ("", "a();"),
        ):
            said = self.same(False, old, new)
            self.assertRegex(said, r"web/a\.ts:\d+:\d+: was “.*”, is “.*”")

    def test_it_says_where(self):
        self.assertIn("web/a.ts:3:", self.same(False, "a();\n\nlet b = c + 1;", "a();\n\nlet b: number = c - 1;"))

    def test_a_script_that_is_gone(self):
        self.same(True, "a();", "a();")
        (self.root / "web/main.js").unlink()
        code, said = self.run_it("tools/ts-same.py", "HEAD")
        self.assertEqual(code, 1)
        self.assertIn("web/main.js: is gone", said)

    def test_what_was_typescript_already(self):
        self.same(True, "a();", "a() as string;")
        for command in (["add", "-A", "web"], ["-c", "user.name=x", "-c", "user.email=x@receiver.example", "commit", "-qm", "y"]):
            subprocess.run(["git", "-C", str(self.root), *command], check=True)
        self.assertEqual(self.run_it("tools/ts-same.py", "HEAD")[0], 0)
        self.write("made/a.js", "b();")
        self.assertEqual(self.run_it("tools/ts-same.py", "HEAD", "web/a.ts")[0], 1)
        self.assertIn("no commit", self.run_it("tools/ts-same.py", "nothing")[1])


class OurTypes(unittest.TestCase):
    """The types of the real page: whether they let right code pass and refuse what is wrong."""
    HEAD = """import { on, send } from './connection.js';
import { ask, kept, setFields, type Shelf } from './settings-kit.js';
import { station, store } from './state.js';
import { MODES } from './modes.js';
import { $ } from './util.js';
import { clockTime } from './clock.js';
import { look } from './view.js';
import type { NewSecrets, StationAnswer, StationSettings } from './protocol-types.js';
declare const hz: Hz, khz: Khz, clock: ClockMs, word: string, yes: boolean, file: File, key: keyof NewSecrets, shelf: Shelf<StationAnswer & { failed?: undefined }, StationSettings>;
"""
    RIGHT = """look(khz, 3); send('view', { low_hz: khz * 1000, high_hz: hz, columns: 1 });
send(yes ? 'pause' : 'seek', yes ? { on: true } : { seconds_ago: 1 });
await ask('POST', '/api/sign-out'); await ask('POST', '/api/people', { do: 'remove', id: 1 }); await ask('GET', '/elsewhere.json');
const slugs = await ask('DELETE', `/api/themes/${word}`); if (slugs.failed == null) slugs.map((o) => o.slug);
const places = await ask('GET', yes ? '/api/elsewhere?choosing' : '/api/elsewhere'); if (places.failed == null) places.most_at_once.toFixed();
await ask('POST', `/api/themes?name=${word}`, file); await ask('PUT', '/api/station/secrets', { [key]: 'x' });
setFields(shelf, { region: null, name: 'x', mqtt_topics: (all) => all.filter((t) => t !== 'pager') }, '');
kept({ load: () => ask('GET', '/api/radios'), part: (reply) => reply?.radios.radios ?? [], send: (_, to, reply) => ask('PUT', '/api/radios', { revision: reply.revision, radios: { radios: to } }) });""".splitlines()
    WRONG = """look(hz, 3);
clockTime(clock);
send('view', { low_hz: khz, high_hz: hz, columns: 1 });
send('view', { low_hz: hz, hihg_hz: hz, columns: 1 });
send('viewe', { on: true });
send('seek', {});
send(yes ? 'pause' : 'seek', {});
on('signal', () => {});
on('signals', (m) => m.signls);
on('decoded', (m) => m.item.payload.text);
$('volume');
station.band.lo;
MODES[word];
store.log[0]?.d.slice(1);
await ask('GET', '/api/radio');
await ask('POST', `/api/theme?name=${word}`, file);
await ask('DELETE', '/api/people');
await ask('POST', '/api/people');
await ask('GET', '/api/people', {});
await ask('POST', '/api/people', { do: 'ad', name: 'x' });
(await ask('GET', '/api/radios')).radios;
setFields(shelf, { nme: 'x' }, '');
setFields(shelf, { name: (old) => `${old}x` }, '');
setFields(shelf, { call: null }, '');""".splitlines()

    def test_right_and_wrong(self):
        with tempfile.TemporaryDirectory() as folder:
            root = pathlib.Path(folder).resolve()
            shutil.copytree(ROOT / "web", root / "web", ignore=shutil.ignore_patterns("tests", "help", "*.bin", "*.webm", "*.png"))
            shutil.copy2(ROOT / "tsconfig.json", root)
            shutil.copy2(ROOT / "package.json", root)
            (root / "node_modules").symlink_to(ROOT / "node_modules")
            # Each line is a block, so that names don't meet.
            (root / "web/trial.ts").write_text(self.HEAD + "".join(f"{{ {line} }}\n" for line in self.RIGHT + self.WRONG))
            said = subprocess.run([str(ROOT / "tools/node.sh"), str(ROOT / "node_modules/typescript/bin/tsc"), "--project", str(root), "--pretty", "false"], capture_output=True, text=True).stdout
            self.assertEqual({m for m in re.findall(r"^(\S+?)\(", said, re.M) if not m.endswith("web/trial.ts")}, set(), said)
            wrong, first = {int(n) for n in re.findall(r"trial\.ts\((\d+),", said)}, self.HEAD.count("\n") + 1
            for number, line in enumerate(self.RIGHT + self.WRONG, first):
                with self.subTest(line):
                    self.assertEqual(number in wrong, line in self.WRONG, said)


if __name__ == "__main__":
    unittest.main()
