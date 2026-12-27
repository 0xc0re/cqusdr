//! The little of the C preprocessor that themes rely on: includes, macros and
//! conditions. Enlightenment sends every settings file through one.

use crate::{
    Error,
    archive::{Archive, folder_of},
};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

/// Characters read and written in all, which also bounds the time.
const MOST_WORK: usize = 8 << 20;
const LONGEST_LINE: usize = 64 << 10;
const MOST_MACROS: usize = 10_000;
/// Of one macro. Enlightenment's own have 11 at most.
const MOST_PARAMETERS: usize = 64;
const DEEPEST_INCLUDE: usize = 24;
/// Macros inside macros.
const ROUNDS: usize = 8;

pub const TOO_MUCH: Error = Error::TooBig("its settings are too long");

#[derive(Clone)]
struct Macro {
    /// None for one without parentheses.
    parameters: Option<Vec<String>>,
    body: String,
}

pub struct Preprocessor<'a> {
    archive: &'a Archive,
    macros: HashMap<String, Macro>,
    /// The files being read right now, so that none includes itself.
    open: HashSet<String>,
    work: usize,
}

struct Condition {
    active: bool,
    /// One of its branches was used already.
    taken: bool,
    outside: bool,
}

impl<'a> Preprocessor<'a> {
    pub fn new(archive: &'a Archive) -> Self {
        Self { archive, macros: HashMap::new(), open: HashSet::new(), work: MOST_WORK }
    }

    fn spend(&mut self, work: usize) -> Result<(), Error> {
        self.work = self.work.checked_sub(work).ok_or(TOO_MUCH)?;
        Ok(())
    }

    /// Adds the finished text of a file to `out`. A file that isn't there adds nothing.
    pub fn read(&mut self, path: &str, out: &mut String) -> Result<(), Error> {
        let Some(id) = self.archive.locate(path) else { return Ok(()) };
        if self.open.len() >= DEEPEST_INCLUDE || !self.open.insert(id.clone()) {
            return Ok(());
        }
        let bytes = self.archive.get(path).unwrap_or_default();
        self.spend(bytes.len() + 64)?;
        let text = without_comments(&String::from_utf8_lossy(bytes));
        let mut conditions: Vec<Condition> = Vec::new();
        for line in joined(&text) {
            let line = line.as_ref();
            if line.len() > LONGEST_LINE {
                return Err(TOO_MUCH);
            }
            let active = conditions.last().is_none_or(|c| c.active);
            let Some(directive) = line.trim_start().strip_prefix('#') else {
                if active {
                    let line = self.expand(line)?;
                    self.spend(line.len() + 1)?;
                    out.push_str(&line);
                    out.push('\n');
                }
                continue;
            };
            let directive = directive.trim_start();
            let (word, rest) = directive.split_at(word_length(directive));
            match word {
                "if" | "ifdef" | "ifndef" => {
                    let holds = match word {
                        "if" => self.holds(rest),
                        "ifdef" => self.is_defined(rest),
                        _ => !self.is_defined(rest),
                    };
                    conditions.push(Condition { active: active && holds, taken: holds, outside: active });
                }
                "elif" | "else" => {
                    let holds = word == "else" || self.holds(rest);
                    if let Some(c) = conditions.last_mut() {
                        c.active = c.outside && !c.taken && holds;
                        c.taken |= holds;
                    }
                }
                "endif" => drop(conditions.pop()),
                "define" if active => self.define(rest.trim())?,
                "include" if active => self.include(rest.trim(), folder_of(path), out)?,
                _ => {}
            }
        }
        self.open.remove(&id);
        Ok(())
    }

    fn include(&mut self, what: &str, here: &str, out: &mut String) -> Result<(), Error> {
        let end = if what.starts_with('<') { '>' } else { '"' };
        let Some((name, _)) = what.get(1..).and_then(|w| w.split_once(end)) else { return Ok(()) };
        if end == '>' && name == "definitions" {
            self.add_stock();
            return Ok(());
        }
        let beside = format!("{here}{name}");
        let (first, second) = if end == '>' { (name, beside.as_str()) } else { (beside.as_str(), name) };
        let found = if self.archive.locate(first).is_some() { first } else { second };
        self.read(found, out)
    }

    fn define(&mut self, what: &str) -> Result<(), Error> {
        let (name, rest) = what.split_at(word_length(what));
        if name.is_empty() {
            return Ok(());
        }
        if self.macros.len() >= MOST_MACROS {
            return Err(TOO_MUCH);
        }
        self.spend(what.len())?;
        // The parenthesis has to touch the name, or it belongs to the body.
        let (parameters, body) = match rest.strip_prefix('(').and_then(|r| r.split_once(')')) {
            Some((list, body)) => {
                if list.split(',').count() > MOST_PARAMETERS {
                    return Err(TOO_MUCH);
                }
                let names = list.split(',').map(|p| p.trim().to_owned()).filter(|p| !p.is_empty());
                (Some(names.collect()), body)
            }
            None => (None, rest),
        };
        self.macros.insert(name.into(), Macro { parameters, body: body.trim().into() });
        Ok(())
    }

    /// The macros Enlightenment itself gives to themes, as far as frames need them.
    /// What a theme defined before stays.
    fn add_stock(&mut self) {
        let mut add = |name: &str, parameters: &str, body: String| {
            let parameters = (!parameters.is_empty()).then(|| parameters.split(' ').map(String::from).collect());
            self.macros.entry(name.into()).or_insert(Macro { parameters, body });
        };
        for (name, parameters, body) in STOCK {
            add(name, parameters, (*body).into());
        }
        for state in crate::config::STATES {
            let picture = format!("__{state} file; __FILLRULE fill; __EDGE_SCALING l r t b");
            add(&format!("IMAGE_{state}"), "file fill l r t b", picture);
            let words = format!("__{state} font; __DRAWING_EFFECT effect; __FORGROUND_COLOR fg; __BACKGROUND_COLOR bg");
            add(&format!("TEXT_{state}"), "font effect fg bg", words);
        }
    }

    fn is_defined(&self, what: &str) -> bool {
        let what = what.trim_start();
        let name = &what[..word_length(what)];
        self.macros.contains_key(name) || ALWAYS_DEFINED.contains(&name)
    }

    /// Numbers, names, `defined(NAME)` and `!`, which is all that themes use.
    fn holds(&self, what: &str) -> bool {
        // Counted, not nested: a hostile line can hold thousands of them.
        let (mut what, mut turned) = (what.trim(), false);
        while let Some(rest) = what.strip_prefix('!') {
            (what, turned) = (rest.trim_start(), !turned);
        }
        turned != self.is_true(what)
    }

    fn is_true(&self, what: &str) -> bool {
        if let Some(name) = what.strip_prefix("defined") {
            return self.is_defined(name.trim_start().trim_start_matches('('));
        }
        match self.macros.get(what) {
            Some(m) if m.parameters.is_none() => number(&m.body) != 0,
            _ => number(what) != 0 || ALWAYS_DEFINED.contains(&what),
        }
    }

    fn expand(&mut self, line: &str) -> Result<String, Error> {
        let mut line = line.to_owned();
        for _ in 0..ROUNDS {
            let Some(next) = self.expand_once(&line)? else { break };
            line = next;
        }
        Ok(line)
    }

    /// None if there was nothing to replace. Words in quotes stay as they are.
    fn expand_once(&mut self, line: &str) -> Result<Option<String>, Error> {
        let (mut out, mut rest, mut changed, mut calls, mut spent) = (String::new(), line, false, true, 0);
        while let Some(c) = rest.chars().next() {
            let length = match c {
                '"' => rest[1..].find('"').map_or(rest.len(), |i| i + 2),
                _ => word_length(rest),
            };
            if length == 0 || c == '"' {
                let (same, after) = rest.split_at(length.max(c.len_utf8()));
                out.push_str(same);
                rest = after;
                continue;
            }
            let (word, after) = rest.split_at(length);
            rest = after;
            let replacement = match self.macros.get(word) {
                None => None,
                Some(Macro { parameters: None, body }) => Some(body.clone()),
                Some(Macro { parameters: Some(names), body }) if calls => match arguments(after) {
                    Some((given, after)) => {
                        rest = after;
                        Some(filled(body, names, &given))
                    }
                    None => {
                        // Looking again for every name on a line without its end would take forever.
                        calls = !after.trim_start().starts_with('(');
                        None
                    }
                },
                Some(_) => None,
            };
            if replacement.is_some() {
                changed = true;
                spent += self.macros[word].body.len();
            }
            out.push_str(replacement.as_deref().unwrap_or(word));
            if out.len() > LONGEST_LINE || spent > self.work {
                return Err(TOO_MUCH);
            }
        }
        self.spend(out.len() + spent)?;
        Ok(changed.then_some(out))
    }
}

/// What is given in parentheses, and the text after them.
fn arguments(text: &str) -> Option<(Vec<&str>, &str)> {
    let text = text.trim_start().strip_prefix('(')?;
    let (mut depth, mut start, mut given) = (0, 0, Vec::new());
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => {
                given.push(text[start..i].trim());
                return Some((given, &text[i + 1..]));
            }
            ')' => depth -= 1,
            ',' if depth == 0 => {
                given.push(text[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    None
}

/// A macro's body with its parameters filled in, also inside quotes as old preprocessors did.
fn filled(body: &str, names: &[String], given: &[&str]) -> String {
    let (mut out, mut rest) = (String::new(), body);
    while let Some(c) = rest.chars().next() {
        let length = word_length(rest);
        let (word, after) = rest.split_at(if length == 0 { c.len_utf8() } else { length });
        rest = after;
        let value = names.iter().position(|n| n == word).and_then(|i| given.get(i));
        out.push_str(value.unwrap_or(&word));
        if out.len() > LONGEST_LINE {
            break;
        }
    }
    out
}

/// How long the name at the start of `text` is, or 0. A number is no name.
fn word_length(text: &str) -> usize {
    if text.starts_with(|c: char| c.is_ascii_digit()) {
        return 0;
    }
    text.find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(text.len())
}

/// The number a text begins with, or 0, as Enlightenment reads them.
pub fn number(text: &str) -> i32 {
    let text = text.trim_start();
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    let value = digits
        .bytes()
        .take_while(u8::is_ascii_digit)
        .fold(0_i32, |n, d| n.saturating_mul(10).saturating_add(i32::from(d - b'0')));
    if text.starts_with('-') { -value } else { value }
}

fn without_comments(text: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(text.len()), text);
    while let Some((before, after)) = rest.split_once("/*") {
        out.push_str(before);
        out.push(' ');
        let (comment, next) = after.split_once("*/").unwrap_or((after, ""));
        out.extend(comment.chars().filter(|c| *c == '\n'));
        rest = next;
    }
    out.push_str(rest);
    out
}

/// Lines, where one ending in a backslash goes on in the next.
fn joined(text: &str) -> impl Iterator<Item = Cow<'_, str>> {
    let mut lines = text.split('\n');
    std::iter::from_fn(move || {
        let goes_on = |line: &'_ str| line.trim_end().ends_with('\\');
        let first = lines.next()?;
        if !goes_on(first) {
            return Some(first.into());
        }
        let mut all = first.trim_end().trim_end_matches('\\').to_owned();
        for next in lines.by_ref() {
            all.push(' ');
            all.push_str(next.trim_end().trim_end_matches('\\'));
            if !goes_on(next) {
                break;
            }
        }
        Some(all.into())
    })
}

const ALWAYS_DEFINED: &[&str] =
    &["ENLIGHTENMENT_VERSION", "ENLIGHTENMENT_ROOT", "ENLIGHTENMENT_BIN", "ENLIGHTENMENT_THEME"];

/// Name, parameters and what it stands for.
const STOCK: &[(&str, &str, &str)] = &[
    (
        "BEGIN_BORDER",
        "name left right top bottom",
        "__BORDER __BGN; __NAME name; __BORDER_SIZE_LEFT left; __BORDER_SIZE_RIGHT right; \
         __BORDER_SIZE_TOP top; __BORDER_SIZE_BOTTOM bottom",
    ),
    ("END_BORDER", "", "__END"),
    ("BORDER_CHANGES_SHAPE", "", "__CHANGES_SHAPE __ON"),
    ("BORDER_SHADE_DIRECTION", "direction", "__SHADE_DIRECTION direction"),
    ("BORDER_SHADE_UP", "", "__SHADE_DIRECTION __UP"),
    ("BORDER_GROUP_NAME", "name", "__BORDER_GROUP_NAME name"),
    (
        "BEGIN_BORDER_PART",
        "iclass w1 w2 h1 h2",
        "__BORDER_PART __BGN; __ICLASS iclass; __MIN_WIDTH w1; __MAX_WIDTH w2; __MIN_HEIGHT h1; __MAX_HEIGHT h2",
    ),
    ("END_BORDER_PART", "", "__END"),
    ("BORDER_PART_KEEP_WHEN_SHADED", "value", "__KEEP_WHEN_SHADED value"),
    ("BORDER_PART_KEEP_ON_TOP", "", "__KEEP_ON_TOP __ON"),
    ("BORDER_PART_ACTION", "aclass", "__ACLASS aclass"),
    ("BORDER_PART_CURSOR", "cursor", "__CURSOR cursor"),
    ("BORDER_PART_TITLE", "tclass", "__TCLASS tclass; __FLAGS __FLAG_TITLE"),
    ("BORDER_PART_TITLE_AND_ICON", "tclass", "__TCLASS tclass; __FLAGS __FLAG_TITLE_AND_ICON"),
    ("BORDER_PART_MINI_ICON", "", "__FLAGS __FLAG_MINI_ICON"),
    (
        "BORDER_PART_REGION",
        "o1 x1p x1 y1p y1 o2 x2p x2 y2p y2",
        "__TOPLEFT_ORIGIN o1; __TOPLEFT_X_PERCENTAGE x1p; __TOPLEFT_X_ABSOLUTE x1; __TOPLEFT_Y_PERCENTAGE y1p; \
         __TOPLEFT_Y_ABSOLUTE y1; __BOTTOMRIGHT_ORIGIN o2; __BOTTOMRIGHT_X_PERCENTAGE x2p; \
         __BOTTOMRIGHT_X_ABSOLUTE x2; __BOTTOMRIGHT_Y_PERCENTAGE y2p; __BOTTOMRIGHT_Y_ABSOLUTE y2",
    ),
    ("BEGIN_IMAGE", "name", "__ICLASS __BGN; __NAME name"),
    ("IMAGE_PADDING", "l r t b", "__PADDING l r t b"),
    ("END_IMAGE", "", "__END"),
    ("BEGIN_TEXT", "name", "__TCLASS __BGN; __NAME name"),
    ("TEXT_JUSTIFY_LEFT", "", "__JUSTIFICATION 0"),
    ("TEXT_JUSTIFY_CENTER", "", "__JUSTIFICATION 512"),
    ("TEXT_JUSTIFY_RIGHT", "", "__JUSTIFICATION 1024"),
    ("END_TEXT", "", "__END"),
    ("BEGIN_ACLASS", "name type", "__ACLASS __BGN; __NAME name; __TYPE type"),
    ("ACLASS_ACTION", "action event", "__EVENT event; __ACTION action"),
    ("ACLASS_ACTION_WITH_TOOLTIP", "action event tooltip", "__EVENT event; __ACTION action"),
    ("ACLASS_SHOW_MENU", "menu event", "__EVENT event; __ACTION __A_SHOW_MENU menu"),
    ("END_ACLASS", "", "__END"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_like_enlightenment_does() {
        for (text, value) in [("19P", 19), ("-7", -7), ("--", 0), ("", 0), ("+3", 3), ("99999999999", i32::MAX)] {
            assert_eq!(number(text), value, "{text}");
        }
    }

    #[test]
    fn lines_go_on_after_a_backslash() {
        let lines: Vec<_> = joined("a \\\n b\nc\n").collect();
        assert_eq!(lines, ["a   b", "c", ""]);
        assert_eq!(without_comments("a/* b\n */c /* d"), "a \nc  ");
    }
}
