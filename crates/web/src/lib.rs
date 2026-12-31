//! The browser app, built into the program. The server decides who may load
//! what and adds the security headers.

mod help;

use bytes::Bytes;
use flate2::{Compression, write::GzEncoder};
use std::{collections::HashMap, io::Write, sync::OnceLock};

macro_rules! files {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_bytes!(concat!("../../../web/", $name)))),*]
    };
}

/// Every file of the app. Nothing outside this list can be served.
const FILES: &[(&str, &[u8])] = files![
    "activity.js",
    "adif.js",
    "ask-help.js",
    "audio.js",
    "band-pages.js",
    "bands.js",
    "bookmarks.js",
    "captions.js",
    "chat.js",
    "clock.js",
    "close-up.js",
    "connection.js",
    "connections.js",
    "day.js",
    "decode-page.js",
    "demo.js",
    "dial.js",
    "digits.js",
    "dock.js",
    "elsewhere-page.js",
    "elsewhere-visitors.js",
    "elsewhere.js",
    "families.js",
    "film-pc.webm",
    "film-phone.webm",
    "film.js",
    "fingers.js",
    "first.js",
    "follow-along.js",
    "forget.js",
    "frequencies.js",
    "gallery.js",
    "globe-light.js",
    "go-to.js",
    "grab.js",
    "grid.js",
    "ground.js",
    "heard.js",
    "help-text.js",
    "help.js",
    "history.js",
    "hold.js",
    "hum.js",
    "icon.png",
    "icon.svg",
    "index.html",
    "kept-page.js",
    "kit.js",
    "labels.js",
    "land.js",
    "lanes.js",
    "levels.js",
    "line.js",
    "link-out.js",
    "link.js",
    "listeners.js",
    "lock-screen.js",
    "logbook.js",
    "look-page.js",
    "look-picker.js",
    "looks.js",
    "loud.js",
    "main.js",
    "map-data.js",
    "map-detail.bin",
    "map-flat.js",
    "map-items.js",
    "map-panel.js",
    "map-receivers.js",
    "map-view.js",
    "map-world.bin",
    "marker-window.js",
    "markers.js",
    "mixer-worklet.js",
    "modes.js",
    "nets.js",
    "notify.js",
    "on-air.js",
    "open-settings.js",
    "others.js",
    "overs.js",
    "overview.js",
    "peek.js",
    "people.js",
    "picture.js",
    "pictures.js",
    "play-day.js",
    "protocol.js",
    "pump.js",
    "quick-look.js",
    "radio-finder.js",
    "radio-pages.js",
    "radio-store.js",
    "ramps.js",
    "reader.js",
    "receiver-window.js",
    "receivers.js",
    "relief.js",
    "repeaters.js",
    "rest-page.js",
    "rows.js",
    "said.js",
    "scope.js",
    "search.js",
    "settings-kit.js",
    "settings-words.js",
    "settings.js",
    "share.js",
    "sheet.js",
    "sign-in.js",
    "signals.js",
    "silent.js",
    "sound-page.js",
    "state.js",
    "station-card.js",
    "station-page.js",
    "station-store.js",
    "stay.js",
    "stereo.js",
    "style.css",
    "table.js",
    "talk-bar.js",
    "talk-list.js",
    "talk.js",
    "theme-settings.js",
    "themes.js",
    "timeline.js",
    "together.js",
    "tones.js",
    "traces.js",
    "util.js",
    "view.js",
    "views.js",
    "watch.js",
    "waterfall.js",
    "way-back.js",
    "welcome.js",
    "whole.js",
    "windows.js",
    "words.js",
    "world.js",
];

/// Changes whenever any file of the app does, so open pages can tell that they are old.
pub fn version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| {
        let topics = help::TOPICS.iter().map(|&(name, text)| (name, text.as_bytes()));
        fingerprint(FILES.iter().copied().chain(topics))
    })
}

fn fingerprint<'a>(files: impl Iterator<Item = (&'a str, &'a [u8])>) -> String {
    // FNV-1a: only has to be the same for the same files.
    let mix = |hash: u64, byte: &u8| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
    let all = files.flat_map(|(name, bytes)| name.as_bytes().iter().chain(bytes));
    format!("{:016x}", all.fold(0xcbf2_9ce4_8422_2325, mix))
}

/// Files are asked for under this folder, whose name changes with every version.
/// Anything between here and the browser may keep them for good.
pub fn folder() -> String {
    format!("v-{}/", version())
}

/// One thing a browser can ask for, ready to be sent. Copies share its bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub kind: &'static str,
    pub plain: Bytes,
    /// The same, compressed. Only for text, and only where that makes it smaller.
    pub gzip: Option<Bytes>,
}

impl File {
    pub fn new(name: &str, plain: impl Into<Bytes>) -> Self {
        let (kind, plain) = (content_type(name), plain.into());
        let is_text = !matches!(kind, "image/png" | "video/webm" | "application/octet-stream");
        let gzip = is_text.then(|| gzip(&plain)).flatten().filter(|small| small.len() < plain.len());
        Self { kind, plain, gzip }
    }
}

fn gzip(plain: &[u8]) -> Option<Bytes> {
    let mut out = GzEncoder::new(Vec::new(), Compression::best());
    out.write_all(plain).ok()?;
    Some(out.finish().ok()?.into())
}

/// The page, which must never be kept: it names the folder of this version and the station.
pub const PAGE: &str = "index.html";
/// The topics of Help, all in one: not among the files, as it is made of those in `web/help/`.
const HELP: &str = "help.json";
/// What a phone needs to put the page on its home screen.
pub const MANIFEST: &str = "manifest.webmanifest";
/// What a station says of itself until its owner has a sentence of their own.
pub const ABOUT: &str = "Hear what an antenna picks up, from across town to across the world.";

/// A file of the app, without a slash before its name. The page is not among them, see [`front`].
pub fn asset(name: &str) -> Option<File> {
    static READY: OnceLock<HashMap<&str, File>> = OnceLock::new();
    let all = READY.get_or_init(|| {
        let but_page = FILES.iter().filter(|(name, _)| *name != PAGE);
        let mut all: HashMap<_, _> = but_page.map(|(name, bytes)| (*name, File::new(name, *bytes))).collect();
        all.insert(HELP, File::new(HELP, help::joined()));
        all
    });
    all.get(name).cloned()
}

/// The two files that say whose station this is.
pub fn front(station: &str, about: &str) -> Vec<(&'static str, File)> {
    let about = if about.is_empty() { ABOUT } else { about };
    vec![(PAGE, File::new(PAGE, page(station, about))), (MANIFEST, File::new(MANIFEST, manifest(station, about)))]
}

fn page(station: &str, about: &str) -> String {
    let folder = folder();
    let ours = ["style.css", "icon.svg", "icon.png", "main.js"];
    let page = ours.iter().fold(include_str!("../../../web/index.html").to_owned(), |page, file| {
        page.replace(&format!("=\"/{file}\""), &format!("=\"/{folder}{file}\""))
    });
    // Without these a browser finds the modules only one after another, as it reads them.
    let early: String =
        modules().iter().map(|name| format!("<link rel=\"modulepreload\" href=\"/{folder}{name}\">\n")).collect();
    let name = escape(station);
    // Neither can hold what is looked for here, because quotes in them are escaped.
    page.replace("<script type=\"module\"", &format!("{early}<script type=\"module\""))
        .replace("<title>cqusdr</title>", &format!("<title>{name}</title>"))
        .replace(&format!("content=\"{ABOUT}\""), &format!("content=\"{}\"", escape(about)))
        .replace("\"og:title\" content=\"cqusdr\"", &format!("\"og:title\" content=\"{name}\""))
}

fn manifest(station: &str, about: &str) -> String {
    let icon = |file: &str, sizes: &str, kind: &str, purpose: &str| serde_json::json!({ "src": format!("/{}{file}", folder()), "sizes": sizes, "type": kind, "purpose": purpose });
    serde_json::json!({
        "id": "/",
        "name": station,
        "short_name": station,
        "description": about,
        "start_url": "/",
        "scope": "/",
        "display": "standalone",
        "background_color": "#0a1215",
        "theme_color": "#0a1215",
        "icons": [
            icon("icon.png", "512x512", "image/png", "any"),
            icon("icon.png", "512x512", "image/png", "maskable"),
            icon("icon.svg", "any", "image/svg+xml", "any"),
        ],
    })
    .to_string()
}

/// For text and for values in quotes.
fn escape(words: &str) -> String {
    let mut out = String::with_capacity(words.len());
    for c in words.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Every module that has to be there before `main.js` can run, nearest first. Those that are
/// loaded later, with `import()`, are not among them.
fn modules() -> Vec<&'static str> {
    let mut found = vec!["main.js"];
    let mut next = 0;
    while let Some(name) = found.get(next) {
        let text = FILES.iter().find(|(file, _)| file == name).and_then(|(_, b)| std::str::from_utf8(b).ok());
        for wanted in text.into_iter().flat_map(imports) {
            if let Some((file, _)) = FILES.iter().find(|(file, _)| *file == wanted)
                && !found.contains(file)
            {
                found.push(file);
            }
        }
        next += 1;
    }
    found.remove(0);
    found
}

fn imports(script: &str) -> impl Iterator<Item = &str> {
    script.split(" from './").skip(1).filter_map(|rest| rest.split_once('\'').map(|(name, _)| name))
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("webm") => "video/webm",
        Some("webmanifest") => "application/manifest+json",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Read, path::Path};

    /// One of the two files of the front, as a browser gets it.
    fn shown(name: &str, station: &str) -> String {
        let (_, file) = front(station, "").into_iter().find(|(file, _)| *file == name).expect("there");
        String::from_utf8(file.plain.to_vec()).expect("text")
    }

    #[test]
    fn the_page_and_its_files_say_what_they_are() {
        let page = shown(PAGE, "Home");
        assert!(page.starts_with("<!doctype html>"));
        assert_eq!(front("Home", "")[0].1.kind, "text/html; charset=utf-8");
        assert_eq!(asset("main.js").expect("a script").kind, "text/javascript; charset=utf-8");
        assert_eq!(asset("style.css").expect("a style sheet").kind, "text/css; charset=utf-8");
        assert_eq!(asset(PAGE), None, "it has to name the station");
    }

    #[test]
    fn nothing_else_can_be_reached() {
        for path in [
            "../Cargo.toml",
            "..",
            "",
            "/main.js",
            "tests/standin.py",
            "%2e%2e/Cargo.toml",
            "./main.js",
            "main.js/",
            "\0",
        ] {
            assert!(asset(path).is_none(), "{path}");
        }
    }

    #[test]
    fn help_comes_in_one_piece_with_every_topic() {
        let file = asset("help.json").expect("built in");
        assert_eq!(file.kind, "application/json; charset=utf-8");
        assert!(file.gzip.is_some());
        let all: HashMap<String, String> = serde_json::from_slice(&file.plain).expect("json");
        assert_eq!(all.len(), 43);
        for (name, text) in help::TOPICS {
            assert_eq!(all[*name], *text);
        }
        assert!(asset("help/chat.md").is_none() && asset("chat.md").is_none());
    }

    #[test]
    fn the_version_changes_with_the_topics() {
        let topics = help::TOPICS.iter().map(|&(name, text)| (name, text.as_bytes()));
        let files = FILES.iter().copied();
        assert_eq!(version(), fingerprint(files.clone().chain(topics)));
        assert_ne!(version(), fingerprint(files));
    }

    #[test]
    fn every_file_of_the_app_is_built_in() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web");
        let mut there: Vec<_> = fs::read_dir(folder)
            .expect("the web folder")
            .filter_map(|e| e.ok().filter(|e| e.path().is_file())?.file_name().into_string().ok())
            .collect();
        there.sort();
        assert_eq!(FILES.iter().map(|(name, _)| *name).collect::<Vec<_>>(), there);
    }

    /// The page must work where inline scripts, inline styles and other sites are forbidden.
    #[test]
    fn the_page_fits_a_strict_content_policy() {
        let page = shown(PAGE, "Home").to_lowercase();
        assert!(!page.contains("<style") && !page.contains(" style=") && !page.contains(" onclick="));
        assert_eq!(page.matches("<script").count(), page.matches("<script type=\"module\" src=\"/").count());
        assert!(!page.contains("http://") && !page.contains("https://"));
    }

    #[test]
    fn text_is_compressed_and_pictures_and_maps_are_not() {
        for (name, bytes) in FILES.iter().filter(|(name, _)| *name != PAGE) {
            let file = asset(name).expect("built in");
            assert_eq!(file.plain, *bytes);
            let is_text = ![".bin", ".png", ".webm"].iter().any(|kind| name.ends_with(kind));
            assert_eq!(file.gzip.is_some(), is_text, "{name}");
            let Some(small) = file.gzip else { continue };
            let mut back = Vec::new();
            flate2::read::GzDecoder::new(&small[..]).read_to_end(&mut back).expect("gzip");
            assert_eq!(back, *bytes, "{name}");
        }
    }

    #[test]
    fn the_films_are_small_and_only_come_when_asked_for() {
        let page = shown(PAGE, "Home");
        for name in ["film-pc.webm", "film-phone.webm"] {
            let film = asset(name).expect("built in");
            assert_eq!(film.kind, "video/webm");
            assert!(film.plain.len() <= 3_000_000, "{name} has {} bytes", film.plain.len());
        }
        assert!(!page.contains("film"));
    }

    #[test]
    fn the_page_asks_at_once_for_every_module_it_starts_with() {
        let page = shown(PAGE, "Home");
        let asked: Vec<_> = page
            .split("<link rel=\"modulepreload\" href=\"/")
            .skip(1)
            .filter_map(|rest| rest.split_once('"')?.0.strip_prefix(&folder()))
            .collect();
        assert_eq!(asked, modules());
        assert!(asked.contains(&"clock.js") && !asked.contains(&"main.js"));
        for late in
            ["demo.js", "help-text.js", "mixer-worklet.js", "settings-words.js", "settings.js", "radio-pages.js"]
        {
            assert!(!asked.contains(&late), "{late} is only for when it is used");
        }
        for name in asked.iter().chain(&["main.js"]) {
            let (_, text) = FILES.iter().find(|(file, _)| file == name).expect("there");
            let text = std::str::from_utf8(text).expect("text");
            // However they are written, all that a module needs are among them.
            let needed = text.split('\n').filter(|l| l.contains("from '") || l.starts_with("import '"));
            for line in needed {
                let file = line.split("'./").nth(1).and_then(|l| l.split('\'').next()).expect(line);
                assert!(file == "main.js" || asked.contains(&file), "{name}: {line}");
            }
        }
    }

    #[test]
    fn a_hostile_name_stays_a_name() {
        let hostile = "</title><script src=\"/x.js\">'&\\\n\u{202e}";
        let (page, plain) = (shown(PAGE, hostile), shown(PAGE, "Home"));
        assert_eq!(page.matches('<').count(), plain.matches('<').count());
        assert_eq!(page.matches('"').count(), plain.matches('"').count());
        assert_eq!(page.matches("&lt;/title&gt;&lt;script src=&quot;/x.js&quot;&gt;&#39;&amp;").count(), 2);
        let manifest: serde_json::Value = serde_json::from_str(&shown(MANIFEST, hostile)).expect("json");
        assert_eq!(manifest["name"], hostile);
        assert_eq!(manifest["short_name"], hostile);
        assert_eq!(manifest["display"], "standalone");
    }

    #[test]
    fn the_owners_sentence_is_on_the_page_and_stays_text() {
        let hostile = "\"><script src=\"/x.js\"></script> \"og:title\" content=\"cqusdr\"";
        let files = front("Home", hostile);
        let text = |n: usize| std::str::from_utf8(&files[n].1.plain).expect("text");
        let (page, plain) = (text(0), shown(PAGE, "Home"));
        assert_eq!(page.matches('<').count(), plain.matches('<').count());
        assert_eq!(page.matches('"').count(), plain.matches('"').count());
        assert_eq!(page.matches("content=\"&quot;&gt;&lt;script").count(), 2);
        assert!(!page.contains(ABOUT) && page.contains("\"og:title\" content=\"Home\""));
        let manifest: serde_json::Value = serde_json::from_str(text(1)).expect("json");
        assert_eq!(manifest["description"], hostile);
    }

    #[test]
    fn the_link_says_whose_station_it_is_and_its_icons_are_there() {
        let page = shown(PAGE, "Tom's radio");
        assert!(page.contains("<title>Tom&#39;s radio</title>"));
        assert!(page.contains("<meta property=\"og:title\" content=\"Tom&#39;s radio\">"));
        assert_eq!(page.matches(&format!("content=\"{ABOUT}\"")).count(), 2);
        assert!(page.contains(&format!("<link rel=\"manifest\" href=\"/{MANIFEST}\">")));
        let manifest: serde_json::Value = serde_json::from_str(&shown(MANIFEST, "Tom's radio")).expect("json");
        for icon in manifest["icons"].as_array().expect("icons") {
            let name = icon["src"].as_str().and_then(|s| s.strip_prefix('/')?.strip_prefix(&folder())).expect("ours");
            assert_eq!(asset(name).expect("built in").kind, icon["type"]);
        }
    }
}
