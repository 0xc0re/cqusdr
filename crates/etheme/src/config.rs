//! Enlightenment's settings: blocks of lines, each a key and its values.

use crate::{
    Error,
    archive::Archive,
    preprocess::{Preprocessor, TOO_MUCH},
};

/// The states a picture or a text can be drawn in.
pub const STATES: &[&str] = &[
    "NORMAL",
    "HILITED",
    "CLICKED",
    "NORMAL_ACTIVE",
    "HILITED_ACTIVE",
    "CLICKED_ACTIVE",
    "NORMAL_STICKY",
    "HILITED_STICKY",
    "CLICKED_STICKY",
    "NORMAL_ACTIVE_STICKY",
    "NORMAL_ACTIVE_HILITED",
    "NORMAL_ACTIVE_CLICKED",
    "HILITED_ACTIVE_STICKY",
    "CLICKED_ACTIVE_STICKY",
];
const DEEPEST: usize = 24;
/// In all files together. Each takes many times its length in memory.
const MOST_WORDS: usize = 200_000;

#[derive(Debug, Default)]
pub struct Block {
    pub key: String,
    head: Option<String>,
    pub lines: Vec<Vec<String>>,
    pub blocks: Vec<Block>,
}

impl Block {
    /// Written after the key, or on a line of its own.
    pub fn name(&self) -> Option<&str> {
        self.head.as_deref().or_else(|| self.value("__NAME"))
    }

    /// The first value of the first line with this key.
    pub fn value(&self, key: &str) -> Option<&str> {
        self.lines.iter().find(|l| l[0] == key)?.get(1).map(String::as_str)
    }

    /// Every block with one of these keys, however deep: a theme that forgot an
    /// end has all that follows inside the wrong block.
    fn collect<'a>(&'a self, keys: &[&str], found: &mut Vec<&'a Block>) {
        for block in &self.blocks {
            if keys.contains(&block.key.as_str()) {
                found.push(block);
            }
            block.collect(keys, found);
        }
    }
}

pub struct Settings {
    root: Block,
}

impl Settings {
    pub fn read(archive: &Archive) -> Result<Self, Error> {
        let mut preprocessor = Preprocessor::new(archive);
        let mut root = Block::default();
        let mut words = MOST_WORDS;
        let mut add = |file: &str, root: &mut Block| -> Result<(), Error> {
            let mut text = String::new();
            preprocessor.read(file, &mut text)?;
            root.blocks.append(&mut parse(&text, &mut words)?.blocks);
            Ok(())
        };
        for file in ["borders.cfg", "imageclasses.cfg", "textclasses.cfg", "actionclasses.cfg"] {
            add(file, &mut root)?;
        }
        let mut settings = Self { root };
        // Some keep everything in one file.
        if settings.all(&["__BORDER"]).is_empty() {
            add("init.cfg", &mut settings.root)?;
        }
        Ok(settings)
    }

    pub fn all(&self, keys: &[&str]) -> Vec<&Block> {
        let mut found = Vec::new();
        self.root.collect(keys, &mut found);
        found
    }
}

/// As forgiving as Enlightenment: a stray end is ignored and a missing one made up for.
/// Fails when there are more words than are `left`.
fn parse(text: &str, left: &mut usize) -> Result<Block, Error> {
    let mut open = vec![Block::default()];
    for line in text.split('\n') {
        for statement in statements(line) {
            let mut words: Vec<String> = Vec::new();
            *left = left.checked_sub(statement.len()).ok_or(TOO_MUCH)?;
            for word in statement {
                match word.as_str() {
                    "__BGN" => {
                        let top = open.last_mut();
                        // The key may stand alone on the line before.
                        let words = if words.is_empty() {
                            top.and_then(|t| t.lines.pop()).unwrap_or_default()
                        } else {
                            std::mem::take(&mut words)
                        };
                        begin(&mut open, words);
                    }
                    "__END" => {
                        end_line(&mut open, &mut words);
                        end(&mut open);
                    }
                    _ => words.push(word),
                }
            }
            end_line(&mut open, &mut words);
        }
    }
    while open.len() > 1 {
        end(&mut open);
    }
    Ok(open.pop().unwrap_or_default())
}

fn begin(open: &mut Vec<Block>, words: Vec<String>) {
    let mut words = words.into_iter();
    let key = words.next().unwrap_or_default();
    // No kind of block goes inside its own kind, so the one before was never ended.
    if open.len() >= DEEPEST || open.len() > 1 && open.last().is_some_and(|b| b.key == key) {
        end(open);
    }
    open.push(Block { key, head: words.next(), ..Block::default() });
}

fn end_line(open: &mut [Block], words: &mut Vec<String>) {
    if let Some(block) = open.last_mut().filter(|_| !words.is_empty()) {
        block.lines.push(std::mem::take(words));
    }
}

fn end(open: &mut Vec<Block>) {
    if open.len() > 1
        && let Some(done) = open.pop()
        && let Some(outer) = open.last_mut()
    {
        outer.blocks.push(done);
    }
}

/// A line's statements, which semicolons divide, as words. Quotes join what they
/// touch: `"BUTTON_"NAME` is one word.
fn statements(line: &str) -> Vec<Vec<String>> {
    let mut all = vec![Vec::new()];
    let (mut word, mut in_word, mut quoted) = (String::new(), false, false);
    let mut characters = line.chars().peekable();
    while let Some(c) = characters.next() {
        let comment = c == '#' || c == '/' && characters.peek() == Some(&'/');
        if c == '"' {
            quoted = !quoted;
            in_word = true;
        } else if quoted || !(c.is_whitespace() || c == ';' || c == '\\' || comment) {
            word.push(c);
            in_word = true;
        } else {
            if std::mem::take(&mut in_word)
                && let Some(words) = all.last_mut()
            {
                words.push(std::mem::take(&mut word));
            }
            if comment {
                break;
            }
            if c == ';' {
                all.push(Vec::new());
            }
        }
    }
    if in_word && let Some(words) = all.last_mut() {
        words.push(word);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_read_however_they_are_written() {
        let text = "__END\n__BORDER\n__BGN\n__NAME \"BIG \"ONE; __X 1 2 // no\n__PART FIRST __BGN\n__PART __BGN; __Y \"a;b\"; __END\n__END\n__Z 3";
        let all = parse(text, &mut 100).expect("not much");
        let border = &all.blocks[0];
        assert_eq!((border.key.as_str(), border.name()), ("__BORDER", Some("BIG ONE")));
        assert_eq!(border.lines[1], ["__X", "1", "2"]);
        assert_eq!(border.blocks.iter().map(Block::name).collect::<Vec<_>>(), [Some("FIRST"), None]);
        assert_eq!(border.blocks[1].value("__Y"), Some("a;b"));
        assert_eq!(all.value("__Z"), Some("3"));
    }

    #[test]
    fn endless_nesting_is_cut_short() {
        let text: String = (0..100_000).map(|i| format!("__A{i} __BGN\n")).collect();
        assert!(parse(&text, &mut 200_000).is_ok() && parse(&text, &mut 199_999).is_err());
    }
}
