//! What `build.rs` makes of the folder `web`: the list of the files of the app, and JavaScript from its TypeScript.
//! Types are only blanked out, so every line and column stays where it is in the source.

use std::{cell::RefCell, collections::BTreeMap, fs, path::Path, rc::Rc};
use swc_common::{
    BytePos, SourceMap,
    errors::{DiagnosticBuilder, Emitter, Handler},
    sync::Lrc,
};
use swc_ts_fast_strip::{Options, operate};

/// What the app may consist of, besides `.ts`. Anything else in the folder is there by mistake.
const KINDS: &[&str] = &["bin", "css", "html", "js", "png", "svg", "webm"];

/// Every file of the app as Rust source: a slice of names with their bytes, in order of the names.
/// JavaScript that was made here lies in `out`, everything else is taken from the folder as it is.
pub fn list(folder: &Path, out: &Path) -> Result<String, String> {
    let mut found = BTreeMap::new();
    let entries = fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    for entry in entries {
        let path = entry.map_err(|e| format!("{}: {e}", folder.display()))?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        // Folders hold no files of the app, and names with a dot in front belong to editors and systems.
        if !path.is_file() || name.starts_with('.') {
            continue;
        }
        let (stem, kind) = name.rsplit_once('.').unwrap_or((&name, ""));
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        if stem.is_empty() || !stem.chars().all(plain) || !(kind == "ts" || KINDS.contains(&kind)) {
            return Err(format!("web/{name}: no file of the app is called like this, see crates/web/src/sources.rs"));
        }
        let (served, place) = if kind == "ts" {
            let source = fs::read_to_string(&path).map_err(|e| format!("web/{name}: {e}"))?;
            let served = format!("{stem}.js");
            fs::write(out.join(&served), erase(&name, &source)?).map_err(|e| format!("{served}: {e}"))?;
            (served, "env!(\"OUT_DIR\"), \"/")
        } else {
            (name.clone(), "env!(\"CARGO_MANIFEST_DIR\"), \"/../../web/")
        };
        if found.insert(served.clone(), place).is_some() {
            return Err(format!(
                "web/{stem}.ts and web/{stem}.js are both there, and both would be served as {served}"
            ));
        }
    }
    let lines =
        found.iter().map(|(name, place)| format!("    ({name:?}, include_bytes!(concat!({place}{name}\"))),\n"));
    Ok(format!("&[\n{}]\n", lines.collect::<String>()))
}

/// The same text with blanks for its types. What would need more than that, such as an `enum`, is refused.
pub fn erase(name: &str, source: &str) -> Result<String, String> {
    let (places, first) = (Lrc::<SourceMap>::default(), First::default());
    let handler = Handler::with_emitter(false, false, Box::new(first.clone()));
    let options = Options { module: Some(true), ..Options::default() };
    operate(&places, &handler, source.to_owned(), options).map(|made| made.code).map_err(|error| {
        match first.0.borrow_mut().take() {
            Some((what, Some(at))) => {
                let at = places.lookup_char_pos(at);
                format!("web/{name}:{}:{}: {what}", at.line, at.col.0 + 1)
            }
            Some((what, None)) => format!("web/{name}: {what}"),
            None => format!("web/{name}: {error}"),
        }
    })
}

/// What is wrong, and where that is, if it is anywhere.
type Complaint = (String, Option<BytePos>);

/// Keeps the first complaint.
#[derive(Clone, Default)]
struct First(Rc<RefCell<Option<Complaint>>>);

impl Emitter for First {
    fn emit(&mut self, what: &mut DiagnosticBuilder<'_>) {
        let at = what.span.primary_span().map(|span| span.lo);
        self.0.borrow_mut().get_or_insert_with(|| (what.message(), at));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// A folder with these files, and one for what is made of them.
    fn folders(test: &str, files: &[(&str, &str)]) -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("cq-web-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (folder, out) = (base.join("web"), base.join("out"));
        fs::create_dir_all(&folder).expect("a folder");
        fs::create_dir_all(&out).expect("a folder");
        for (name, text) in files {
            fs::write(folder.join(name), text).expect("a file");
        }
        (folder, out)
    }

    fn tried(test: &str, files: &[(&str, &str)]) -> Result<String, String> {
        let (folder, out) = folders(test, files);
        let result = list(&folder, &out);
        fs::remove_dir_all(folder.parent().expect("the base")).expect("gone again");
        result
    }

    #[test]
    fn new_files_get_into_the_list_by_themselves() {
        let files = [("b.ts", "export const b: number = 1;"), ("a.js", "let a;"), ("map.bin", ""), (".a.js.swp", "")];
        let list = tried("list", &files).expect("a list");
        let names: Vec<_> = list.lines().filter_map(|l| l.trim().strip_prefix("(\"")?.split('"').next()).collect();
        assert_eq!(names, ["a.js", "b.js", "map.bin"]);
        assert_eq!(list.matches("OUT_DIR").count(), 1, "{list}");
        assert!(list.contains("(\"b.js\", include_bytes!(concat!(env!(\"OUT_DIR\"), \"/b.js\")))"), "{list}");
    }

    #[test]
    fn one_name_from_two_sources_is_refused() {
        let said = tried("both", &[("same.js", ""), ("same.ts", "")]).expect_err("refused");
        assert!(said.contains("web/same.ts and web/same.js"), "{said}");
    }

    #[test]
    fn what_is_there_by_mistake_is_refused() {
        for name in ["main.js~", "notes.txt", "types.d.ts", "Main.js", "a\"b.js", "main"] {
            let said = tried("stray", &[(name, "")]).expect_err(name);
            assert!(said.starts_with(&format!("web/{name}:")), "{said}");
        }
    }

    #[test]
    fn a_broken_file_is_named_with_its_line() {
        let said = tried("broken", &[("good.js", ""), ("bad.ts", "const a = 1;\n\nconst é = 2, = 3;\n")]);
        assert!(said.as_ref().is_err_and(|s| s.starts_with("web/bad.ts:3:14: ")), "{said:?}");
        let said = erase("open.ts", "function f() {\n  return 1;\n").expect_err("no end");
        assert!(said.starts_with("web/open.ts:2:"), "{said}");
    }

    #[test]
    fn what_is_more_than_a_type_is_refused() {
        for text in [
            "enum A { B }",
            "namespace A { export const b = 1 }",
            "class A { constructor(private b: number) {} }",
            "import a = require('./a.js');",
            "export = 1;",
            "const a = <number>b;",
        ] {
            let said = erase("more.ts", &format!("let first: number;\n{text}\n")).expect_err(text);
            assert!(said.starts_with("web/more.ts:2:"), "{text}: {said}");
        }
    }

    #[test]
    fn types_become_blanks_and_nothing_moves() {
        // A `;` may take the place of a type, so that what is before and after it doesn't become one.
        for (text, wanted) in [
            ("const a: Map<string, number[]> = new Map<string, number[]>();", "const a = new Map();"),
            ("import type { A } from './a.js';\nimport { b, type C } from './b.js';", "; import { b, } from './b.js';"),
            ("interface A {\n  b: 'é';\n}\ntype B = A | null;\nexport type { A, B };\nlet c;", "; let c;"),
            ("const a = b as unknown as string, d = e!.f!, g = h satisfies I;", "const a = b, d = e.f, g = h;"),
            (
                "function f(this: Window, a?: number, ...b: string[]): a is 1 { return a! < 2 }",
                "function f( a, ...b) { return a < 2 }",
            ),
            ("const f = async <T extends object>(a: T): Promise<T> => a;", "const f = async (a) => a;"),
            ("a = b as any\n(c).d()", "a = b;(c).d()"),
            (
                "class A<T> extends B<T> implements C { d?: T; readonly e = 1; declare f: T }",
                "class A extends B { d; e = 1; }",
            ),
            ("const a = `é ${b as string} : string`; // a: string", "const a = `é ${b} : string`; // a: string"),
        ] {
            let made = erase("blank.ts", text).expect(text);
            assert_eq!(made.encode_utf16().count(), text.encode_utf16().count(), "{text}\n{made}");
            assert_eq!(made.lines().count(), text.lines().count(), "{text}\n{made}");
            let packed = |s: &str| s.split_whitespace().collect::<String>();
            assert_eq!(packed(&made), packed(wanted), "{text}\n{made}");
        }
    }

    /// Such as those of the messages, which are made from `crates/proto`. Nobody loads what is left of it.
    #[test]
    fn a_file_with_nothing_but_types_is_welcome() {
        let text = "// Made by a test.\nexport type A = { \"kind\": \"a\", b: Array<number> | null, };\nexport interface C { d?: A }\n";
        let list = tried("types", &[("only-types.ts", text)]).expect("a list");
        assert!(list.contains("(\"only-types.js\", "), "{list}");
        let made = erase("only-types.ts", text).expect("no more than types");
        assert!(made.lines().skip(1).all(|line| line.chars().all(|c| c == ' ' || c == ';')), "{made}");
        // With `import type` nothing of the import is left either.
        let made =
            erase("user.ts", "import type { A } from './only-types.js';\nlet a: A;").expect("no more than types");
        assert!(!made.contains("only-types"), "{made}");
    }

    #[test]
    fn the_scripts_of_the_app_go_through_it_unchanged() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web");
        let mut seen = 0;
        for entry in fs::read_dir(folder).expect("the web folder") {
            let path = entry.expect("a file").path();
            if path.extension().is_some_and(|kind| kind == "js") {
                let text = fs::read_to_string(&path).expect("text");
                let made = erase(&path.file_name().expect("a name").to_string_lossy(), &text);
                assert!(made.as_ref() == Ok(&text), "{}: {:?}", path.display(), made.err());
                seen += 1;
            }
        }
        println!("{seen} scripts, all unchanged");
    }
}
