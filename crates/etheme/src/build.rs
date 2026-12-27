//! From Enlightenment's settings to what the page needs.

use crate::{
    Error, Imported,
    archive::{Archive, LONGEST_PATH},
    config::{Block, STATES, Settings},
    picture::Pixels,
    preprocess::number,
    theme::{Borders, Color, Effect, MOST_PARTS, Part, Picture, Theme, Tile, Title, Widget},
};
use std::collections::{BTreeMap, HashMap};

/// Real frames need a few dozen.
const MOST_PICTURES: usize = 300;
/// Width times height of all of them together.
const MOST_PIXELS: u64 = 12_000_000;

const LIGHT: Color = Color([0xff, 0xe1, 0xc8]);
const DARK: Color = Color([0x0c, 0x10, 0x12]);

/// What the page asks for, and the states that will do, the best first. An
/// active window never borrows from an inactive one's hover or click, as in Enlightenment.
const FRAME_LOOKS: &[(&str, &[&str])] = &[("normal", &["NORMAL"]), ("normalActive", &["NORMAL_ACTIVE", "NORMAL"])];
const BUTTON_LOOKS: &[(&str, &[&str])] = &[
    ("normal", &["NORMAL"]),
    ("normalActive", &["NORMAL_ACTIVE", "NORMAL"]),
    ("hoverActive", &["HILITED_ACTIVE", "NORMAL_ACTIVE", "NORMAL"]),
    ("pressedActive", &["CLICKED_ACTIVE", "NORMAL_ACTIVE", "NORMAL"]),
    (
        "toggledActive",
        &["NORMAL_ACTIVE_STICKY", "NORMAL_STICKY", "CLICKED_ACTIVE", "CLICKED", "NORMAL_ACTIVE", "NORMAL"],
    ),
];
const WIDGETS: &[(&str, &[&str], Color)] = &[
    ("dialog", &["DIALOG"], Color([0x10, 0x19, 0x1d])),
    ("button", &["DIALOG_WIDGET_BUTTON", "DIALOG_BUTTON"], Color([0x33, 0x33, 0x33])),
    ("trough", &["DIALOG_WIDGET_SLIDER_BASE_HORIZONTAL"], Color([0, 0, 0])),
    ("knob", &["DIALOG_WIDGET_SLIDER_KNOB_HORIZONTAL"], Color([0xf2, 0xc1, 0x4e])),
];

pub fn build(archive: &Archive, settings: &Settings, name: &str) -> Result<Imported, Error> {
    let borders = settings.all(&["__BORDER"]);
    let has_parts = |b: &&&Block| b.blocks.iter().any(|p| p.key == "__BORDER_PART");
    let border = borders.iter().find(|b| b.name() == Some("DEFAULT") && has_parts(b));
    let border = border.or_else(|| borders.iter().find(has_parts)).ok_or(Error::NoFrame)?;

    // Of several with one name, the last counts.
    let named = |keys| settings.all(keys).into_iter().filter_map(|b| Some((b.name()?, b))).collect::<HashMap<_, _>>();
    let looks: HashMap<_, _> = named(&["__ICLASS"]).into_iter().map(|(name, b)| (name, Look::read(b))).collect();
    let texts = named(&["__TCLASS", "__TEXT_CLASS"]);
    let actions = named(&["__ACLASS"]);
    let mut art = Art { archive, seen: HashMap::new(), files: BTreeMap::new(), pixels: 0, missing: 0 };

    let mut parts = Vec::new();
    let mut title = Title { color: Color([255; 3]), effect: Effect::None, shade: None };
    for block in border.blocks.iter().filter(|b| b.key == "__BORDER_PART").take(MOST_PARTS) {
        let (part, words) = read_part(block, &looks, &actions, &texts, &mut art);
        if part.is_title {
            title = words.unwrap_or(title);
        }
        parts.push(part);
    }
    if parts.iter().all(|p| p.img.is_empty()) {
        return Err(Error::NoFrame);
    }

    let mut widgets = BTreeMap::new();
    for (widget, classes, usual) in WIDGETS {
        let look = classes.iter().find_map(|c| looks.get(c));
        let states = [("normal", "NORMAL"), ("hilited", "HILITED"), ("clicked", "CLICKED")];
        let mut all: BTreeMap<_, _> = states
            .iter()
            .filter_map(|(state, from)| Some((String::from(*state), art.widget(look?, widget, from, *usual)?)))
            .collect();
        all.entry("normal".into()).or_insert_with(|| describe(None, [0; 2], *usual));
        widgets.insert(String::from(*widget), all);
    }

    let side = |name| number(border.value(name).unwrap_or_default());
    let borders = Borders {
        left: side("__BORDER_SIZE_LEFT"),
        right: side("__BORDER_SIZE_RIGHT"),
        top: side("__BORDER_SIZE_TOP"),
        bottom: side("__BORDER_SIZE_BOTTOM"),
    };
    let mut theme = Theme { name: name.into(), borders, widgets, title, parts };
    theme.tame();
    let mut notes = Vec::new();
    match art.missing {
        0 => {}
        1 => notes.push("1 picture is missing or can't be read. Its place stays empty.".into()),
        n => notes.push(format!("{n} pictures are missing or can't be read. Their places stay empty.")),
    }
    if theme.name.is_empty() {
        theme.name = "Unnamed".into();
    }
    Ok(Imported { theme, pictures: art.files, notes })
}

/// An image class: a file for each state, and how it may be stretched.
struct Look<'a> {
    name: &'a str,
    states: HashMap<&'static str, State<'a>>,
    /// Left, right, top and bottom, for states that say nothing of their own.
    edges: [i32; 4],
    padding: [i32; 4],
}

struct State<'a> {
    file: &'a str,
    edges: Option<[i32; 4]>,
    tile: Option<Tile>,
}

fn state(key: &str) -> Option<&'static str> {
    STATES.iter().find(|s| key.strip_prefix("__") == Some(s)).copied()
}

fn four(line: &[String]) -> Option<[i32; 4]> {
    let numbers = [line.get(1)?, line.get(2)?, line.get(3)?, line.get(4)?];
    Some(numbers.map(|n| number(n)))
}

impl<'a> Look<'a> {
    fn read(block: &'a Block) -> Self {
        let mut look =
            Self { name: block.name().unwrap_or_default(), states: HashMap::new(), edges: [0; 4], padding: [0; 4] };
        let mut now = "";
        for line in &block.lines {
            let Some(value) = line.get(1) else { continue };
            match line[0].as_str() {
                "__EDGE_SCALING" => {
                    let Some(edges) = four(line) else { continue };
                    look.edges = edges;
                    if let Some(state) = look.states.get_mut(now) {
                        state.edges = Some(edges);
                    }
                }
                "__PADDING" => look.padding = four(line).unwrap_or(look.padding),
                "__FILLRULE" => {
                    if let Some(state) = look.states.get_mut(now) {
                        state.tile = tile(value);
                    }
                }
                key => {
                    if let Some(state) = state(key) {
                        now = state;
                        look.states.insert(state, State { file: value, edges: None, tile: None });
                    }
                }
            }
        }
        look
    }
}

fn tile(rule: &str) -> Option<Tile> {
    let bits = match rule {
        "__TILE_H" => 1,
        "__TILE_V" => 2,
        "__TILE" => 3,
        rule => number(rule),
    };
    // 4 and 8 are the same with a whole number of tiles.
    match (bits & 5 != 0, bits & 10 != 0) {
        (true, true) => Some(Tile::Both),
        (true, false) => Some(Tile::Across),
        (false, true) => Some(Tile::Down),
        (false, false) => None,
    }
}

/// The pictures that are used, each decoded and kept once.
struct Art<'a> {
    archive: &'a Archive,
    seen: HashMap<String, Option<Seen>>,
    files: BTreeMap<String, Vec<u8>>,
    pixels: u64,
    missing: usize,
}

#[derive(Clone)]
struct Seen {
    file: String,
    size: [u32; 2],
    color: Option<Color>,
}

impl Art<'_> {
    fn picture(&mut self, look: &Look, state: &str, name: &str) -> Option<(Picture, Seen)> {
        let from = look.states.get(state)?;
        let path = self.archive.locate(from.file).unwrap_or_else(|| from.file.chars().take(LONGEST_PATH).collect());
        let seen = match self.seen.get(&path) {
            Some(seen) => seen.clone(),
            None => {
                let seen = self.bring(from.file, &format!("{name}_{}", state.to_lowercase()));
                self.missing += usize::from(seen.is_none());
                self.seen.insert(path, seen.clone());
                seen
            }
        }?;
        // Two edges that are too much for the picture together give way, the far one first.
        let fit = |near: i32, far: i32, size: u32| {
            let near = near.clamp(0, size as i32) as u32;
            (near, (far.max(0) as u32).min(size - near))
        };
        let [left, right, top, bottom] = from.edges.unwrap_or(look.edges);
        let ((left, right), (top, bottom)) = (fit(left, right, seen.size[0]), fit(top, bottom, seen.size[1]));
        Some((Picture(seen.file.clone(), top, right, bottom, left), seen))
    }

    fn bring(&mut self, asked: &str, name: &str) -> Option<Seen> {
        if self.files.len() >= MOST_PICTURES || self.pixels >= MOST_PIXELS {
            return None;
        }
        let pixels = Pixels::read(self.archive.get(asked)?)?;
        self.pixels += u64::from(pixels.width) * u64::from(pixels.height);
        let mut file = format!("{name}.png");
        for n in 2.. {
            if !self.files.contains_key(&file) {
                break;
            }
            file = format!("{name}_{n}.png");
        }
        self.files.insert(file.clone(), pixels.to_png()?);
        Some(Seen { file, size: [pixels.width, pixels.height], color: pixels.color() })
    }

    fn widget(&mut self, look: &Look, widget: &str, state: &str, usual: Color) -> Option<Widget> {
        let (picture, seen) = self.picture(look, state, &format!("w_{widget}"))?;
        Some(describe(Some(picture), seen.size, seen.color.unwrap_or(usual)))
    }
}

fn describe(img: Option<Picture>, size: [u32; 2], bg: Color) -> Widget {
    let ink = if bg.contrast(LIGHT) >= bg.contrast(DARK) { LIGHT } else { DARK };
    Widget { img, size, bg, ink, contrast: (bg.contrast(ink) * 10.0).round() / 10.0 }
}

/// One piece of the frame, and the look of its words if it holds the title.
fn read_part(
    block: &Block,
    looks: &HashMap<&str, Look>,
    actions: &HashMap<&str, &Block>,
    texts: &HashMap<&str, &Block>,
    art: &mut Art,
) -> (Part, Option<Title>) {
    let last = |key: &str| block.lines.iter().rev().find(|l| l[0] == key).and_then(|l| l.get(1)).map(String::as_str);
    let n = |key: &str| number(last(key).unwrap_or_default());
    let origin = |key: &str| last(key).map_or(-1, number);
    let class = last("__ICLASS").unwrap_or_default();
    let look = looks.get(class);
    let (button, action) = job(last("__ACLASS"), class, actions);

    let (mut img, mut tiles) = (BTreeMap::new(), BTreeMap::new());
    if let Some(look) = look {
        let stem = stem(look.name);
        for (slot, states) in if button.is_some() { BUTTON_LOOKS } else { FRAME_LOOKS } {
            // Some only have pictures for other states. Any is better than none.
            let states = states.iter().chain(STATES);
            let found = states.copied().find_map(|s| Some((s, art.picture(look, s, &stem)?.0)));
            if let Some((state, picture)) = found {
                img.insert(String::from(*slot), picture);
                tiles.extend(look.states[state].tile.map(|t| (String::from(*slot), t)));
            }
        }
    }

    let flags = block.lines.iter().filter(|l| l[0] == "__FLAGS").flat_map(|l| &l[1..]);
    let is_title = flags.into_iter().any(|f| f == "__FLAG_TITLE" || f == "__FLAG_TITLE_AND_ICON");
    let words =
        if is_title { last("__TCLASS").and_then(|t| texts.get(t)).or_else(|| texts.get("TEXT1")) } else { None };
    let justified = words.and_then(|w| w.lines.iter().rev().find(|l| l[0] == "__JUSTIFICATION")?.get(1));
    let [pad_left, pad_right, pad_top, pad_bottom] = look.map_or([0; 4], |l| l.padding);
    let (max_w, max_h) = (n("__MAX_WIDTH"), n("__MAX_HEIGHT"));
    let part = Part {
        id: class.into(),
        tl_xp: n("__TOPLEFT_X_PERCENTAGE"),
        tl_xa: n("__TOPLEFT_X_ABSOLUTE"),
        tl_yp: n("__TOPLEFT_Y_PERCENTAGE"),
        tl_ya: n("__TOPLEFT_Y_ABSOLUTE"),
        br_xp: n("__BOTTOMRIGHT_X_PERCENTAGE"),
        br_xa: n("__BOTTOMRIGHT_X_ABSOLUTE"),
        br_yp: n("__BOTTOMRIGHT_Y_PERCENTAGE"),
        br_ya: n("__BOTTOMRIGHT_Y_ABSOLUTE"),
        tl_origin: origin("__TOPLEFT_ORIGIN"),
        br_origin: origin("__BOTTOMRIGHT_ORIGIN"),
        min_w: n("__MIN_WIDTH"),
        max_w,
        min_h: n("__MIN_HEIGHT"),
        max_h,
        is_title,
        vertical: is_title && max_w > 0 && max_h == 0,
        pad_left,
        pad_right,
        pad_top,
        pad_bottom,
        justification: justified.map_or(512, |j| match j.as_str() {
            "__LEFT" => 0,
            "__CENTER" => 512,
            "__RIGHT" => 1024,
            j => number(j),
        }),
        keep_when_shaded: last("__KEEP_WHEN_SHADED").is_some_and(|v| v.eq_ignore_ascii_case("__ON") || v == "1"),
        button: button.map(String::from),
        action,
        img,
        tile: tiles,
    };
    (part, words.map(|w| read_words(w)))
}

/// How a title is written on the window in use, or else on any.
fn read_words(block: &Block) -> Title {
    let mut title = Title { color: Color([255; 3]), effect: Effect::None, shade: None };
    // What the active state doesn't say, the normal one does.
    for wanted in ["NORMAL", "NORMAL_ACTIVE"] {
        let mut now = "NORMAL";
        for line in &block.lines {
            now = state(&line[0]).unwrap_or(now);
            if now == wanted {
                read_words_of(line, &mut title);
            }
        }
    }
    if title.effect == Effect::None {
        title.shade = None;
    }
    title
}

fn read_words_of(line: &[String], title: &mut Title) {
    let color = || Some(Color([line.get(1)?, line.get(2)?, line.get(3)?].map(|n| number(n).clamp(0, 255) as u8)));
    match line[0].as_str() {
        "__FORGROUND_COLOR" | "__FOREGROUND_COLOR" | "__COLOR" => title.color = color().unwrap_or(title.color),
        "__BACKGROUND_COLOR" => title.shade = color(),
        "__DRAWING_EFFECT" => {
            title.effect = match line.get(1).map(String::as_str) {
                Some("__EFFECT_SHADOW" | "1") => Effect::Shadow,
                Some("__EFFECT_OUTLINE" | "2") => Effect::Outline,
                _ => Effect::None,
            };
        }
        _ => {}
    }
}

/// What a click on a piece does: a button of ours, and the action a drag stands for.
fn job(asked: Option<&str>, class: &str, actions: &HashMap<&str, &Block>) -> (Option<&'static str>, String) {
    let Some(asked) = asked else {
        let class = class.to_uppercase();
        let guess = NAMED.iter().find(|(part, _)| class.contains(part)).map(|(_, button)| *button);
        return (guess, "ACTION_MOVE".into());
    };
    // Enlightenment's own actions, by their names.
    let button = match asked {
        "ACTION_KILL" | "ACTION_CLOSE" => Some("close"),
        "ACTION_ICONIFY" => Some("minimize"),
        "ACTION_SHADE" | "ACTION_AUTOSHADE" => Some("shade"),
        "ACTION_STICK" => Some("onAllDesktops"),
        "ACTION_MAX" | "ACTION_MAXH" | "ACTION_MAXW" => Some("maximizeRestore"),
        _ => None,
    };
    if button.is_some() || matches!(asked, "ACTION_MOVE" | "ACTION_RESIZE" | "ACTION_RESIZE_H" | "ACTION_RESIZE_V") {
        return (button, asked.into());
    }
    // A theme's own, by the first thing it does.
    let does = actions.get(asked).and_then(|b| b.value("__ACTION")).unwrap_or_default();
    let does = does.strip_suffix("_NG").unwrap_or(does);
    let (button, action) = match does {
        "__A_KILL" | "__A_KILL_NASTY" => (Some("close"), "ACTION_KILL"),
        "__A_ICONIFY" => (Some("minimize"), "ACTION_ICONIFY"),
        "__A_SHADE" => (Some("shade"), "ACTION_SHADE"),
        "__A_STICK" => (Some("onAllDesktops"), "ACTION_STICK"),
        "__A_MAX_SIZE" | "__A_MAX_WIDTH" | "__A_MAX_HEIGHT" | "__A_ZOOM" | "__A_FULLSCREEN" => {
            (Some("maximizeRestore"), "ACTION_MAX")
        }
        "__A_RESIZE" => (None, "ACTION_RESIZE"),
        "__A_RESIZE_H" => (None, "ACTION_RESIZE_H"),
        "__A_RESIZE_V" => (None, "ACTION_RESIZE_V"),
        _ => (None, "ACTION_MOVE"),
    };
    (button, action.into())
}

const NAMED: &[(&str, &str)] = &[
    ("BUTTON_CLOSE", "close"),
    ("BUTTON_KILL", "close"),
    ("BUTTON_MAX", "maximizeRestore"),
    ("BUTTON_ICONIFY", "minimize"),
    ("BUTTON_MINIMIZE", "minimize"),
    ("BUTTON_SHADE", "shade"),
    ("BUTTON_STICK", "onAllDesktops"),
];

/// The start of the file names for a class.
fn stem(name: &str) -> String {
    let plain: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    let plain: String = plain.trim_matches('_').chars().take(60).collect();
    if plain.is_empty() { "part".into() } else { plain }
}
