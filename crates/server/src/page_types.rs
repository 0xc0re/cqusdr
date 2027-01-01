//! Writes `web/protocol-types.ts`: the messages on the websocket, the heads of the binary frames,
//! and what each route of `/api` takes and gives, as TypeScript. Only a test, so nothing of it is
//! in the server. When a type changes, this writes the file again:
//!
//! ```text
//! CQ_WRITE_TYPES=1 tools/capped.sh cargo test -p cq-server --lib page_types
//! ```
//!
//! A type gets here by `#[cfg_attr(test, derive(ts_rs::TS))]`, and what isn't a message by its
//! route in [`routes`]. What ts-rs can't know has to be said at the field:
//!
//! - `ts(optional)` for one that is left out when it is `None`. Otherwise it would be null.
//! - `ts(optional = nullable)` for one that a page may leave out, or null.
//! - `ts(as = "Hz")` for a frequency.
//!
//! `tools/types-seen.py` holds the types against what the server really says.

use crate::{
    bookmarks, changes, check, deeds, door,
    elsewhere::{self, directory, guests, never},
    finding, gallery, heard, http, keeping,
    limits::RadioNumber,
    links, map, markers, names, openwebrx, options, overview, people, programs, repeaters, reports, settings, themes,
};
use cq_proto::{
    At, ClientMsg, Decoded, MOST_TRACES, Mode, PROTOCOL_VERSION, Payload, RxSpec, ServerMsg,
    decoder::{Position, Word},
    frame,
    message::{Level, OURS},
    privacy::Topic,
};
use std::{collections::BTreeMap, fs, path::PathBuf};
use ts_rs::{Config, TS, TypeVisitor};

#[path = "../tests/seen/mod.rs"]
mod seen;

const RENEW: &str = "CQ_WRITE_TYPES=1 tools/capped.sh cargo test -p cq-server --lib page_types";
const WIDTH: usize = 110;

/// The content of a file.
#[derive(TS)]
#[ts(rename = "Upload", type = "string | Blob")]
struct File;

/// The types by their names, and the lines of `Api`.
struct Book {
    config: Config,
    types: BTreeMap<String, String>,
    routes: Vec<String>,
}

impl TypeVisitor for Book {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        // What has no place for a file has no declaration either, such as a string.
        if T::output_path().is_none() {
            T::visit_generics(self);
            return T::visit_dependencies(self);
        }
        let docs = T::docs().map(|docs| comment(&docs, "")).unwrap_or_default();
        let text = format!("{docs}export {}\n", laid_out(&T::decl(&self.config)));
        match self.types.insert(T::ident(&self.config), text.clone()) {
            Some(old) => assert_eq!(old, text, "two types have one name. Give one of them ts(rename = \"...\")"),
            None => T::visit_dependencies(self),
        }
    }
}

impl Book {
    fn name<T: TS + 'static>(&mut self) -> String {
        self.visit::<T>();
        T::name(&self.config)
    }

    /// What a route takes and gives. What goes wrong is always told in plain words.
    fn route<Body: TS + 'static, Answer: TS + 'static>(&mut self, route: &str) {
        let (body, answer) = (self.name::<Body>(), self.name::<Answer>());
        self.routes.push(format!("  '{route}': {{ body: {body}; answer: {answer} }};\n"));
    }
}

/// Every route that the page asks, but for the files and the live sound. In `{}` is what differs.
/// `PUT` of the station and the door are not here: the page changes only parts of them.
fn routes(b: &mut Book) {
    type No = ();
    b.route::<No, Vec<settings::AlwaysOn>>("GET /api/always");
    b.route::<No, map::Answer>("GET /api/map");
    b.route::<No, Vec<markers::Marker>>("GET /api/markers");
    b.route::<markers::Change, Vec<markers::Marker>>("POST /api/markers");
    b.route::<File, markers::Imported>("POST /api/markers/import");
    b.route::<No, Vec<names::Program>>("GET /api/guide");
    b.route::<File, settings::GuideImported>("POST /api/guide");
    b.route::<No, Vec<bookmarks::Bookmark>>("GET /api/bookmarks");
    b.route::<bookmarks::Change, Vec<bookmarks::Bookmark>>("POST /api/bookmarks");
    b.route::<File, settings::BookmarksImported>("POST /api/bookmarks/import");
    b.route::<File, repeaters::Preview>("POST /api/bookmarks/repeaters");
    b.route::<No, gallery::serve::Answer>("GET /api/gallery");
    b.route::<gallery::serve::Change, No>("POST /api/gallery");
    b.route::<No, heard::Told>("GET /api/heard");
    b.route::<heard::Change, heard::Forgotten>("POST /api/heard");
    b.route::<No, elsewhere::web::Answer>("GET /api/elsewhere");
    b.route::<elsewhere::web::Change, elsewhere::web::Answer>("PUT /api/elsewhere");
    b.route::<directory::web::Band, directory::web::Answer>("POST /api/elsewhere/map");
    b.route::<No, guests::Page>("GET /api/elsewhere/visitors");
    b.route::<guests::Page, guests::Page>("PUT /api/elsewhere/visitors");
    b.route::<No, never::Kept>("GET /api/elsewhere/never");
    b.route::<never::Kept, never::Kept>("PUT /api/elsewhere/never");
    b.route::<http::SignIn, No>("POST /api/sign-in");
    b.route::<No, No>("POST /api/sign-out");
    b.route::<No, settings::RadiosAnswer>("GET /api/radios");
    b.route::<settings::Change, settings::RadiosAnswer>("PUT /api/radios");
    b.route::<File, openwebrx::Import>("POST /api/radios/import");
    b.route::<No, finding::Answer>("GET /api/radios/find");
    b.route::<finding::Look, finding::Answer>("POST /api/radios/find");
    b.route::<No, BTreeMap<String, programs::Seen>>("GET /api/radios/program");
    b.route::<programs::Again, BTreeMap<String, programs::Seen>>("POST /api/radios/program");
    b.route::<No, overview::Answer>("GET /api/overview");
    b.route::<No, changes::Changes>("GET /api/changes");
    b.route::<BTreeMap<String, ()>, check::Report>("POST /api/check");
    b.route::<No, settings::StationAnswer>("GET /api/station");
    b.route::<settings::Part, settings::StationAnswer>("PATCH /api/station");
    b.route::<reports::station::NewSecrets, settings::StationAnswer>("PUT /api/station/secrets");
    b.route::<No, options::Answer>("GET /api/options");
    b.route::<options::Change, options::Answer>("PUT /api/options");
    b.route::<No, keeping::Answer>("GET /api/kept");
    b.route::<keeping::Change, keeping::Answer>("PUT /api/kept");
    b.route::<keeping::Clear, keeping::Answer>("POST /api/kept");
    b.route::<No, settings::ListenersAnswer>("GET /api/listeners");
    b.route::<settings::Guests, settings::ListenersAnswer>("POST /api/listeners");
    b.route::<No, people::Answer>("GET /api/people");
    b.route::<people::Change, people::Answer>("POST /api/people");
    b.route::<No, deeds::Answer>("GET /api/deeds");
    b.route::<No, door::Answer>("GET /api/door");
    b.route::<settings::Part, door::Answer>("PATCH /api/door");
    b.route::<File, door::Answer>("POST /api/door/countries");
    b.route::<No, links::web::Answer>("GET /api/links");
    b.route::<links::web::Change, links::web::Answer>("POST /api/links");
    b.route::<No, links::State>("GET /api/links/follow");
    b.route::<No, Vec<themes::Offer>>("GET /api/themes");
    b.route::<File, themes::Uploaded>("POST /api/themes");
    b.route::<No, Vec<themes::Offer>>("DELETE /api/themes/{slug}");
}

fn written() -> String {
    let config = Config::new().with_large_int("number");
    let mut book = Book { config, types: BTreeMap::new(), routes: Vec::new() };
    book.visit::<ClientMsg>();
    book.visit::<ServerMsg>();
    book.visit::<frame::Header>();
    routes(&mut book);
    let Book { types, routes, .. } = book;
    let kinds = [
        ("spectrum", frame::Kind::Spectrum),
        ("audio", frame::Kind::Audio),
        ("closeUp", frame::Kind::CloseUp),
        ("trace", frame::Kind::Trace),
    ];
    let kinds = kinds.map(|(name, kind)| format!(" {name}: {};", kind as u8)).concat();
    let types: Vec<_> = types.into_values().collect();
    format!(
        "// Made from the types of the server by crates/server/src/page_types.rs. Don't change it by hand:
// {RENEW}
//
// Frequencies are in hertz here, and the page counts in kilohertz. Times that end with _ms are
// milliseconds since 1970, and those with _s seconds.

/** Numbers the page has to share with the server, as types: `const HEADER: FrameHeaderBytes = 20`. */
export type ProtocolVersion = {PROTOCOL_VERSION};
export type FrameHeaderBytes = {};
export type TraceColumns = {};
export type MostTraces = {MOST_TRACES};
export type DbFloor = {};
export type DbScale = {};
/** The station itself among the places a receiver is heard from. */
export type Ours = '{OURS}';
/** The first byte of a binary frame, by what the page calls it. */
export type FrameKinds = {{{kinds} }};

/** What each route takes and gives if all goes well: `Api['GET /api/map']['answer']`. Null is a request
 *  without a body, or an answer without one. What goes wrong is told in plain words. */
export type Api = {{
{}}};

{}",
        frame::HEADER,
        frame::TRACE_COLUMNS,
        frame::DB_FLOOR,
        frame::DB_SCALE,
        routes.concat(),
        types.join("\n"),
    )
}

/// One field to a line, as ts-rs puts everything into one but for comments.
fn laid_out(decl: &str) -> String {
    let decl = decl.trim_end_matches(';');
    let (name, body) = decl.split_once('=').expect("a declaration");
    // Those of a list are lines of their own.
    let one =
        |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ").replace(", }", " }").replace(",}", " }");
    let mut out = format!("{} =", name.trim_end());
    let body = body.trim();
    let parts = split(body, " | ");
    let alone = one(body);
    if !body.contains("/**") && out.len() + alone.len() < WIDTH {
        return format!("{out} {alone};");
    }
    let is_union = parts.len() > 1;
    for part in &parts {
        let start = if is_union { "\n  | " } else { " " };
        out.push_str(start);
        out.push_str(&fields(part.trim(), if is_union { "    " } else { "" }, &one));
    }
    out + ";"
}

/// `{ a: string, b: number }` with a line for each, unless it is short.
fn fields(part: &str, indent: &str, one: &impl Fn(&str) -> String) -> String {
    let short = one(part);
    let inner = part.strip_prefix('{').and_then(|p| p.strip_suffix('}'));
    let Some(inner) = inner.filter(|_| part.contains("/**") || indent.len() + short.len() >= WIDTH) else {
        return short;
    };
    let mut out = String::from("{");
    for field in split(inner, ",").iter().map(|f| f.trim()).filter(|f| !f.is_empty()) {
        // Comments stay as they are, but for where they begin.
        let mut rest = field;
        while let Some(end) = rest.find("*/").filter(|_| rest.starts_with("/**")) {
            out.push_str(&format!("\n{indent}  {}", comment(&rest[..end + 2], &format!("{indent}  ")).trim_end()));
            rest = rest[end + 2..].trim();
        }
        out.push_str(&format!("\n{indent}  {};", one(rest)));
    }
    out + "\n" + indent + "}"
}

/// A comment as we write them.
fn comment(docs: &str, indent: &str) -> String {
    let inner = docs.trim().trim_start_matches("/**").trim_end_matches("*/");
    let lines: Vec<_> = inner.lines().map(|l| l.trim().trim_start_matches('*').trim()).collect();
    format!("/** {} */\n", lines.join("\n").trim().replace('\n', &format!("\n{indent} *  ")))
}

/// Apart at `by`, where that is not in brackets, a comment or a string.
fn split<'a>(text: &'a str, by: &str) -> Vec<&'a str> {
    let (mut parts, mut from, mut depth, mut at, mut quote) = (Vec::new(), 0, 0, 0, None);
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        if quote.is_none() && rest.starts_with("/*") {
            at += rest.find("*/").expect("the end of a comment") + 2;
            continue;
        }
        match c {
            '"' | '\'' if quote == Some(c) => quote = None,
            '"' | '\'' if quote.is_none() => quote = Some(c),
            _ if quote.is_some() => {}
            '{' | '[' | '(' | '<' => depth += 1,
            '}' | ']' | ')' | '>' => depth -= 1,
            _ if depth == 0 && rest.starts_with(by) => {
                parts.push(&text[from..at]);
                at += by.len();
                from = at;
                continue;
            }
            _ => {}
        }
        at += c.len_utf8();
    }
    parts.push(&text[from..]);
    parts
}

#[test]
fn the_page_has_the_types_of_this_server() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/protocol-types.ts");
    let new = written();
    if std::env::var_os("CQ_WRITE_TYPES").is_some() {
        fs::write(&path, &new).expect("written");
    }
    let there = fs::read_to_string(&path).unwrap_or_default();
    let line = there.lines().zip(new.lines()).take_while(|(old, new)| old == new).count() + 1;
    assert!(there == new, "web/protocol-types.ts is not what the server says, from line {line} on. Renew it: {RENEW}");
}

/// The types of the page are only as good as this: hertz that go by as plain numbers mix with kilohertz.
#[test]
fn every_frequency_says_that_it_is_in_hertz() {
    for line in written().lines() {
        let mut words =
            line.trim().split("_hz").skip(1).filter_map(|after| after.trim_start_matches('?').strip_prefix(':'));
        assert!(words.all(|kind| kind.trim_start().starts_with("Hz")), "{line}");
    }
}

/// What no other test makes the server say, or not in all its forms.
#[test]
fn messages_in_their_rarer_forms() {
    let at = At { epoch: 1, sample: 1 << 40 };
    let say = |m: ServerMsg| seen::message("ServerMsg", &serde_json::to_string(&m).expect("json"));
    say(ServerMsg::Levels { levels: vec![Level { id: 1, snr_db: 12.5, active: true }] });
    let position = Position { lat: 42.5, lon: -71.0, radius_km: 0.0, altitude_ft: None };
    let word = |pause| Word { at, text: "Hello".into(), sure: 0.5, pause };
    let text = String::from("CQ");
    for (n, payload) in [
        Payload::Stream { text: text.clone() },
        Payload::Message { text: text.clone(), from: None, to: None, position: None },
        Payload::Message { text, from: Some("K1ABC".into()), to: Some("W9XYZ".into()), position: Some(position) },
        Payload::Message {
            text: String::new(),
            from: None,
            to: None,
            position: Some(Position { altitude_ft: Some(-10), ..position }),
        },
        Payload::Words { words: vec![word(0.0), word(1.5)], draft: true },
        Payload::Words { words: vec![], draft: false },
        Payload::Picture { id: 1, width: 1, line: 0, rgb: vec![0, 1, 255] },
    ]
    .into_iter()
    .enumerate()
    {
        let some = n % 2 == 1;
        let (snr_db, drift) = (some.then_some(-7.5), some.then_some(-1.0));
        let topic = Topic::PublicService;
        let item = Decoded { decoder: "ft8".into(), at, freq_hz: 7_074_000.0, snr_db, drift, topic, payload };
        say(ServerMsg::Decoded { id: some.then_some(1), item });
    }
    let steered = |chosen| links::State { chosen, steered: 3 };
    let spec = RxSpec::new(7_200_000.0, Mode::Lsb);
    let chosen = links::Chosen { id: "a".into(), spec, data: true, radio: RadioNumber::default() };
    for state in [steered(None), steered(Some(chosen))] {
        let json = serde_json::to_string(&state).expect("json");
        seen::message("Api['GET /api/links/follow']['answer']", &json);
    }
}

/// A route that is new has no types until it is in [`routes`].
#[test]
fn every_route_of_the_page_has_its_types() {
    let (types, server) = (written(), include_str!("http.rs"));
    // Files, and the live sound, which other programs listen to.
    let files = ["/api/gallery/{id}", "/api/sound.wav", "/api/backup"];
    let quoted = server.split('"').filter(|q| q.starts_with("/api/") && !files.contains(q));
    for path in quoted {
        assert!(types.contains(&format!(" {path}'")), "{path}");
    }
}
