//! A theme the way the page uses it. The names of the fields are those of
//! `themey`'s frames, which `web/themes.js` lays out.

use crate::Error;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use std::collections::BTreeMap;

const LONGEST_NAME: usize = 40;
pub const MOST_PARTS: usize = 200;
/// Pixels.
const WIDEST_BORDER: i32 = 300;
const FARTHEST: i32 = 10_000;
/// Enlightenment's 100 percent is 1024.
const MOST_PERCENT: i32 = 4096;
const NO_LIMIT: i32 = 99_999_999;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub name: String,
    pub borders: Borders,
    pub widgets: BTreeMap<String, BTreeMap<String, Widget>>,
    pub title: Title,
    pub parts: Vec<Part>,
}

/// How much the frame adds on each side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Borders {
    pub left: i32,
    pub right: i32,
    pub top: i32,
    pub bottom: i32,
}

/// A file, and how far from its top, right, bottom and left edge it must not be stretched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture(pub String, pub u32, pub u32, pub u32, pub u32);

/// How a dialog, button or slider looks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Widget {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub img: Option<Picture>,
    #[serde(default)]
    pub size: [u32; 2],
    pub bg: Color,
    /// The better one to read on `bg`, a light or a dark one, and how well.
    pub ink: Color,
    pub contrast: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    None,
    Shadow,
    Outline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Title {
    pub color: Color,
    pub effect: Effect,
    /// What the effect is drawn in, black if missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shade: Option<Color>,
}

/// The direction a picture is repeated in instead of stretched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tile {
    Across,
    Down,
    Both,
}

/// One piece of the frame. Its corners are a share of the window (P, of 1024)
/// plus pixels (A), or of an earlier piece if an origin isn't -1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Part {
    pub id: String,
    #[serde(rename = "tlXP")]
    pub tl_xp: i32,
    #[serde(rename = "tlXA")]
    pub tl_xa: i32,
    #[serde(rename = "tlYP")]
    pub tl_yp: i32,
    #[serde(rename = "tlYA")]
    pub tl_ya: i32,
    #[serde(rename = "brXP")]
    pub br_xp: i32,
    #[serde(rename = "brXA")]
    pub br_xa: i32,
    #[serde(rename = "brYP")]
    pub br_yp: i32,
    #[serde(rename = "brYA")]
    pub br_ya: i32,
    pub tl_origin: i32,
    pub br_origin: i32,
    pub min_w: i32,
    pub max_w: i32,
    pub min_h: i32,
    pub max_h: i32,
    pub is_title: bool,
    pub vertical: bool,
    pub pad_left: i32,
    pub pad_right: i32,
    pub pad_top: i32,
    pub pad_bottom: i32,
    pub justification: i32,
    pub keep_when_shaded: bool,
    /// What a click does: "close", "minimize", "shade", "onAllDesktops" or "maximizeRestore".
    pub button: Option<String>,
    pub action: String,
    /// By state: "normal", "normalActive", and for buttons more.
    pub img: BTreeMap<String, Picture>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tile: BTreeMap<String, Tile>,
}

impl Theme {
    /// Reads what [`serde_json`] wrote, or the `theme.js` of an older version,
    /// which is one assignment of plain data. It is never run.
    pub fn read(file: &[u8]) -> Result<Self, Error> {
        const DAMAGED: Error = Error::Damaged("its description makes no sense");
        let text = std::str::from_utf8(file).map_err(|_| DAMAGED)?.trim();
        let json = match text.split_once("] = {") {
            Some((_, rest)) if !text.starts_with('{') => format!("{{{}", rest.trim_end_matches([';', '\n', ' '])),
            _ => text.to_owned(),
        };
        let mut theme: Self = serde_json::from_str(&json).map_err(|_| DAMAGED)?;
        let has = |widget: &str| theme.widgets.get(widget).is_some_and(|w| w.contains_key("normal"));
        if !has("dialog") || !has("knob") || theme.pictures().any(|p| !is_file_name(&p.0)) {
            return Err(DAMAGED);
        }
        theme.tame();
        Ok(theme)
    }

    pub fn pictures(&self) -> impl Iterator<Item = &Picture> {
        let widgets = self.widgets.values().flat_map(BTreeMap::values).filter_map(|w| w.img.as_ref());
        self.parts.iter().flat_map(|p| p.img.values()).chain(widgets)
    }

    /// Brings everything into a range that no page is troubled by.
    pub fn tame(&mut self) {
        self.name = tidy_name(&self.name);
        self.parts.truncate(MOST_PARTS);
        for side in [&mut self.borders.left, &mut self.borders.right, &mut self.borders.top, &mut self.borders.bottom] {
            *side = (*side).clamp(0, WIDEST_BORDER);
        }
        for (i, p) in self.parts.iter_mut().enumerate() {
            for share in [&mut p.tl_xp, &mut p.tl_yp, &mut p.br_xp, &mut p.br_yp] {
                *share = (*share).clamp(-MOST_PERCENT, MOST_PERCENT);
            }
            for pixels in [&mut p.tl_xa, &mut p.tl_ya, &mut p.br_xa, &mut p.br_ya] {
                *pixels = (*pixels).clamp(-FARTHEST, FARTHEST);
            }
            for origin in [&mut p.tl_origin, &mut p.br_origin] {
                // Only earlier pieces have a place already.
                if usize::try_from(*origin).map_or(true, |o| o >= i) {
                    *origin = -1;
                }
            }
            for least in [&mut p.min_w, &mut p.min_h] {
                *least = (*least).clamp(0, 4096);
            }
            for most in [&mut p.max_w, &mut p.max_h] {
                *most = (*most).clamp(0, NO_LIMIT);
            }
            for pad in [&mut p.pad_left, &mut p.pad_right, &mut p.pad_top, &mut p.pad_bottom] {
                *pad = (*pad).clamp(0, 1000);
            }
            p.justification = p.justification.clamp(0, 1024);
            p.id = tidy_name(&p.id);
            p.action = tidy_name(&p.action);
        }
    }
}

/// Without control characters or needless space, and short.
pub fn tidy_name(name: &str) -> String {
    let words: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    words.chars().take(LONGEST_NAME).collect::<String>().trim_end().into()
}

/// Safe in an address, on a disk and in a style rule.
pub fn is_file_name(name: &str) -> bool {
    let stem = name.strip_suffix(".png").unwrap_or_default();
    (1..=100).contains(&stem.len()) && stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Red, green and blue, written like "#12ab9f".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color(pub [u8; 3]);

impl Color {
    fn luminance(self) -> f32 {
        let part = |v: u8| match f32::from(v) / 255.0 {
            v if v <= 0.04 => v / 12.92,
            v => ((v + 0.055) / 1.055).powf(2.4),
        };
        let [r, g, b] = self.0.map(part);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    /// From 1, the same, to 21, black and white.
    pub fn contrast(self, other: Self) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let [r, g, b] = self.0;
        to.serialize_str(&format!("#{r:02x}{g:02x}{b:02x}"))
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let text = String::deserialize(from)?;
        let digits = text.strip_prefix('#').filter(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_hexdigit()));
        let value = digits.and_then(|d| u32::from_str_radix(d, 16).ok());
        let [_, r, g, b] = value.ok_or_else(|| de::Error::custom("not a color"))?.to_be_bytes();
        Ok(Self([r, g, b]))
    }
}
