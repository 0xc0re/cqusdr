//! The topics of Help, built into the program: one Markdown file each in `web/help/`.

macro_rules! topics {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_str!(concat!("../../../web/help/", $name)))),*]
    };
}

/// Every file of Help. `README.md` holds the contents.
pub(crate) const TOPICS: &[(&str, &str)] = topics![
    "README.md",
    "about.md",
    "activity.md",
    "aircraft.md",
    "aprs.md",
    "back-in-time.md",
    "balloons-and-satellites.md",
    "captions.md",
    "changing-the-band.md",
    "chat.md",
    "clearer-sound.md",
    "conversations.md",
    "decoding.md",
    "digital-broadcasts.md",
    "digital-voice.md",
    "elsewhere.md",
    "finding.md",
    "first-steps.md",
    "ft8.md",
    "helpers.md",
    "keeping.md",
    "kept.md",
    "keys.md",
    "listeners.md",
    "listening.md",
    "morse.md",
    "nets.md",
    "on-a-phone.md",
    "pictures.md",
    "privacy.md",
    "radios.md",
    "reading-the-waterfall.md",
    "reports.md",
    "rtty-and-psk.md",
    "sensors-and-alerts.md",
    "ships.md",
    "text-modes.md",
    "troubles.md",
    "voice.md",
    "waterfall-in-3d.md",
    "which-mode.md",
    "windows.md",
    "world.md",
];

/// All of them as one object, file name to text.
pub(crate) fn joined() -> Vec<u8> {
    let all: serde_json::Map<_, _> =
        TOPICS.iter().map(|&(name, text)| (name.to_owned(), serde_json::Value::from(text))).collect();
    serde_json::Value::Object(all).to_string().into_bytes()
}

/// The only other site a topic may link to.
#[cfg(test)]
const REPOSITORY: &str = "https://github.com/0xc0re/cqusdr";

/// Whether a file of Help has only what the page draws, and what GitHub shows the same way:
/// every block is one line, or a run of list items, table rows or notes, with an empty line
/// between blocks.
#[cfg(test)]
pub fn check(name: &str, text: &str) -> Result<(), String> {
    #[derive(Clone, Copy, PartialEq)]
    enum Last {
        Empty,
        Alone,
        Item,
        Head,
        Rule,
        Row,
        Note,
    }
    let fail = |line: usize, why: &str| Err(format!("{name} line {line}: {why}"));
    let mut lines = text.strip_suffix('\n').unwrap_or(text).split('\n').zip(1..);
    let title = lines.next().and_then(|(first, _)| first.strip_prefix("# "));
    let Some(title) = title.filter(|t| !t.trim().is_empty() && t.trim() == *t) else {
        return fail(1, "the first line has to be `# Title`");
    };
    if let Err(why) = inline(title) {
        return fail(1, why);
    }
    // The contents and the search show it as it is.
    if title.contains(['`', '*', '[']) {
        return fail(1, "a title has only plain words");
    }
    let (mut last, mut says, mut notes) = (Last::Alone, false, Vec::new());
    for (line, n) in lines {
        if line.trim() != line || line.contains(['\t', '\r']) {
            return fail(n, "no tabs, and no spaces at either end");
        }
        if matches!(last, Last::Head | Last::Rule) && !line.starts_with('|') {
            return fail(n, "a table needs its rule and a row");
        }
        if line.is_empty() {
            last = Last::Empty;
            continue;
        }
        let opens = last == Last::Empty;
        if line.starts_with("<!--") {
            let key = match note(line) {
                Ok(key) => key,
                Err(why) => return fail(n, why),
            };
            if !(opens || last == Last::Note) {
                return fail(n, "an empty line has to come before the notes");
            }
            if notes.contains(&key) {
                return fail(n, "a note of this kind is there already");
            }
            notes.push(key);
            last = Last::Note;
            continue;
        }
        if !notes.is_empty() {
            return fail(n, "notes come at the end of the file");
        }
        let (next, words) = if let Some(cells) = line.strip_prefix('|') {
            let Some(cells) = cells.strip_suffix('|') else { return fail(n, "a row ends with `|`") };
            let cells: Vec<_> = cells.split('|').map(str::trim).collect();
            if cells.len() != 2 || cells.contains(&"") {
                return fail(n, "a table has two columns");
            }
            let next = match last {
                Last::Empty => Last::Head,
                Last::Head if cells == ["---", "---"] => Last::Rule,
                Last::Rule | Last::Row => Last::Row,
                _ => return fail(n, "a table is a head, `| --- | --- |` and rows"),
            };
            says |= next == Last::Row;
            (next, if next == Last::Rule { Vec::new() } else { cells })
        } else if let Some(item) = line.strip_prefix("- ") {
            if !(opens || last == Last::Item) {
                return fail(n, "an empty line has to come before a list");
            }
            says = true;
            (Last::Item, vec![item])
        } else {
            if !opens {
                return fail(n, "an empty line has to come between blocks, and a paragraph is one line");
            }
            let heading = line.strip_prefix("## ");
            says |= heading.is_none();
            (Last::Alone, vec![heading.unwrap_or(line)])
        };
        for words in words {
            if starts_a_block(words) {
                return fail(n, "only `# `, `## `, `- ` and tables begin a block");
            }
            if let Err(why) = inline(words) {
                return fail(n, why);
            }
        }
        last = next;
    }
    let end = text.lines().count();
    if matches!(last, Last::Head | Last::Rule) {
        return fail(end, "a table needs its rule and a row");
    }
    if !says {
        return fail(end, "the topic says nothing");
    }
    Ok(())
}

/// Whether Markdown would make a block of these words that the format doesn't have.
#[cfg(test)]
fn starts_a_block(words: &str) -> bool {
    let after_digits = words.trim_start_matches(|c: char| c.is_ascii_digit());
    let numbered = after_digits.len() < words.len()
        && ([". ", ") "].iter().any(|mark| after_digits.starts_with(mark)) || matches!(after_digits, "." | ")"));
    numbered || ["#", "- ", "+ ", "* ", ">", "---", "===", "```"].iter().any(|mark| words.starts_with(mark))
}

/// The words of one line: plain text, `**bold**`, `` `code` `` and links.
#[cfg(test)]
fn inline(words: &str) -> Result<(), &'static str> {
    let (mut rest, mut plain, mut bold) = (words, String::new(), false);
    while let Some(c) = rest.chars().next() {
        if let Some(code) = rest.strip_prefix('`') {
            let (inside, after) = code.split_once('`').ok_or("a `` ` `` is not closed")?;
            if inside.is_empty() {
                return Err("there is no code between the `` ` ``");
            }
            // What stands on both sides of it doesn't run together.
            plain.push(' ');
            rest = after;
        } else if let Some(link) = rest.strip_prefix('[') {
            let (label, after) = link.split_once("](").ok_or("a `[` that is no link")?;
            let (target, after) = after.split_once(')').ok_or("a link is not closed")?;
            if label.is_empty() || label.contains(['[', ']']) {
                return Err("a link needs words");
            }
            inline(label)?;
            if !leads_somewhere(target) {
                return Err("a link leads to a topic, a settings page or the repository");
            }
            plain.push(' ');
            rest = after;
        } else if let Some(after) = rest.strip_prefix("**") {
            let beside = if bold { plain.chars().last() } else { after.chars().next() };
            if beside.is_none_or(char::is_whitespace) {
                return Err("`**` has to hug its words");
            }
            bold = !bold;
            rest = after;
        } else if rest.starts_with("![") {
            return Err("there are no pictures");
        } else {
            if "*_<\\~[]|".contains(c) {
                return Err("this character needs to be in `` ` ``");
            }
            plain.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    if bold {
        return Err("a `**` is not closed");
    }
    // GitHub makes links of these by itself.
    if plain.contains("://") || plain.contains("www.") {
        return Err("an address has to be a link to the repository, or in `` ` ``");
    }
    let entity = |after: &str| {
        let name = after.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '#');
        name.len() < after.len() && name.starts_with(';')
    };
    if plain.contains('@') {
        return Err("an `@` has to be in `` ` ``");
    }
    if plain.split('&').skip(1).any(entity) {
        return Err("write the character itself");
    }
    Ok(())
}

#[cfg(test)]
fn leads_somewhere(target: &str) -> bool {
    let simple =
        |word: &str| !word.is_empty() && word.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if let Some(page) = target.strip_prefix("settings:") {
        return simple(page);
    }
    if let Some(below) = target.strip_prefix(REPOSITORY) {
        let plain = |c: char| c.is_ascii_alphanumeric() || "-._/#".contains(c);
        return (below.is_empty() || below.starts_with('/')) && below.chars().all(plain) && !below.contains("..");
    }
    target.strip_suffix(".md").is_some_and(simple)
}

/// The kind of a note for the app, if it is one.
#[cfg(test)]
fn note(line: &str) -> Result<&str, &'static str> {
    let inside = line.strip_prefix("<!-- ").and_then(|l| l.strip_suffix(" -->"));
    let (key, value) = inside.and_then(|l| l.split_once(": ")).ok_or("a note is `<!-- kind: words -->`")?;
    if value.trim().is_empty() || value.contains(['<', '>']) {
        return Err("a note needs words");
    }
    let mut words = value.split(' ');
    let place = |word: &str| match word.split_once(':') {
        Some(("view", view)) => ["fall", "3d", "talk", "world"].contains(&view),
        Some(("settings", _)) => leads_somewhere(word),
        Some(_) => false,
        None => {
            ["act", "marks", "chat", "gallery", "clip", "kit", "lg", "places", "pics", "mem", "own"].contains(&word)
        }
    };
    let fine = match key {
        "also" => true,
        "for" => words.all(|w| ["owner", "helper"].contains(&w)),
        "needs" => ["chat", "captions", "world", "3d", "elsewhere"].contains(&value),
        "modes" => value.split(';').all(|mode| !mode.trim().is_empty()),
        "explains" => words.all(place),
        _ => return Err("there is no note of this kind"),
    };
    if fine { Ok(key) } else { Err("this note can't say that") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::Path};

    /// All that the format has.
    const ALL: &str = "# A title

The answer comes first, with **bold**, `code` and [another topic](back-in-time.md).

## A heading

- One, with a link to [a page](settings:radios)
- Two: [the source](https://github.com/0xc0re/cqusdr) and [the guide](https://github.com/0xc0re/cqusdr/blob/main/docs/install.md)

| Keys | What it does |
| --- | --- |
| `?` | Opens **Help** |

<!-- also: axis colors spectrum -->
<!-- for: helper owner -->
<!-- needs: chat -->
<!-- modes: FT8; Morse, all -->
<!-- explains: act view:fall settings:radios -->
";

    #[test]
    fn check_accepts_all_of_the_format() {
        assert_eq!(check("all.md", ALL), Ok(()));
    }

    #[test]
    fn check_refuses_the_rest_and_names_the_line() {
        let after_title = |rest: &str| format!("# A title\n\nAn answer.\n\n{rest}\n");
        // Addresses that only look like the repository's, built here so that none of them is written out.
        let lookalikes = [
            format!("{REPOSITORY}.receiver.example"),
            format!("{REPOSITORY}-more"),
            REPOSITORY.replacen("https:", "http:", 1),
            format!("{REPOSITORY}/../other"),
            format!("{REPOSITORY}/%2e%2e/other"),
        ]
        .map(|address| format!("[a]({address})"));
        for wrong in [
            "### Smaller",
            "Some <b>bold</b> words.",
            "<!-- colour: red -->",
            "<!-- needs: coffee -->",
            "<!-- for: visitor -->",
            "<!-- explains: help -->",
            "<!-- also: -->",
            "[a](https://receiver.example)",
            "[a](../secret.md)",
            "[a](settings:radios usb)",
            "[a](chat.md \"title\")",
            "See https://github.com/0xc0re/cqusdr for more.",
            "See www.receiver.example for more.",
            "| a | b | c |\n| --- | --- | --- |\n| 1 | 2 | 3 |",
            "| a | b |\n| --- | --- |",
            "| a | b |\n| 1 | 2 |",
            "# Another",
            "1. First",
            "- 1. First",
            "* A star",
            "> A quote",
            "```",
            "![picture](chat.md)",
            "A *slanted* word.",
            "A _slanted_ word.",
            "An open **bold.",
            "An open `code.",
            "A [stray bracket.",
            "  Indented.",
            "One line\nand the next.",
            "- An item\n  that goes on.",
            "---",
            "AT&amp;T",
        ]
        .into_iter()
        .chain(lookalikes.iter().map(String::as_str))
        {
            let said = check("wrong.md", &after_title(wrong)).expect_err(wrong);
            assert!(said.starts_with("wrong.md line "), "{said}");
        }
        assert_eq!(check("a.md", &after_title("### x")).expect_err("refused").split(':').next(), Some("a.md line 5"));
    }

    #[test]
    fn check_refuses_a_text_that_is_not_a_topic() {
        for wrong in [
            "",
            "\n",
            "# A title\n",
            "No title.\n",
            "## A heading\n\nWords.\n",
            "# A title\n\n<!-- also: words -->\n\nWords after a note.\n",
            "# A title\r\n\r\nWords.\r\n",
            "# A **bold** title\n\nWords.\n",
            "# A `code` title\n\nWords.\n",
            "# A [title](chat.md)\n\nWords.\n",
        ] {
            check("wrong.md", wrong).expect_err(wrong);
        }
    }

    #[test]
    fn check_refuses_an_address_outside_code() {
        for wrong in [
            "# A title\n\nWrite to someone@receiver.example today.\n",
            "# A title\n\n[someone@receiver.example](chat.md)\n",
            "# Ask @someone\n\nWords.\n",
        ] {
            let said = check("wrong.md", wrong).expect_err(wrong);
            assert!(said.ends_with("an `@` has to be in `` ` ``"), "{said}");
        }
        assert_eq!(check("a.md", "# A title\n\nWrite to `someone@receiver.example` today.\n"), Ok(()));
    }

    #[test]
    fn check_refuses_a_second_note_and_one_without_an_empty_line_before_it() {
        for (wrong, why) in [
            (
                "# A title\n\nWords.\n\n<!-- also: a -->\n<!-- also: b -->\n",
                "line 6: a note of this kind is there already",
            ),
            ("# A title\n\nWords.\n<!-- also: a -->\n", "line 4: an empty line has to come before the notes"),
        ] {
            assert_eq!(check("wrong.md", wrong), Err(format!("wrong.md {why}")));
        }
    }

    #[test]
    fn every_topic_is_in_the_format() {
        for (name, text) in TOPICS {
            assert_eq!(check(name, text), Ok(()));
        }
    }

    #[test]
    fn every_topic_is_built_in() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/help");
        let mut there: Vec<_> = fs::read_dir(folder)
            .expect("the help folder")
            .map(|e| e.expect("an entry").file_name().into_string().expect("a name"))
            .collect();
        there.sort();
        assert_eq!(TOPICS.iter().map(|(name, _)| *name).collect::<Vec<_>>(), there);
    }

    fn text_of(name: &str) -> &'static str {
        TOPICS.iter().find(|(file, _)| *file == name).unwrap_or_else(|| panic!("{name} is not there")).1
    }

    #[test]
    fn the_contents_name_every_topic_once() {
        let mut named = Vec::new();
        for line in text_of("README.md").lines().filter(|l| l.starts_with("- ")) {
            let (title, file) =
                line.strip_prefix("- [").and_then(|l| l.strip_suffix(')')?.split_once("](")).expect(line);
            assert_eq!(text_of(file).lines().next(), Some(format!("# {title}").as_str()), "{file}");
            named.push(file);
        }
        named.sort_unstable();
        let topics: Vec<_> = TOPICS.iter().map(|(name, _)| *name).filter(|n| *n != "README.md").collect();
        assert_eq!(named, topics);
        assert_eq!(topics.len(), 42);
    }

    /// The words of a topic that are not in its headings, tables and notes.
    fn words(text: &str) -> usize {
        let lines = text.lines().filter(|l| !l.starts_with(['#', '|', '<']));
        lines.map(|l| l.strip_prefix("- ").unwrap_or(l).split_whitespace().count()).sum()
    }

    #[test]
    fn words_are_counted_without_headings_tables_and_notes() {
        let text = "# A title\n\nTwo words.\n\n## Not these\n\n- And three more\n\n| a | b |\n| --- | --- |\n| c | d |\n\n<!-- also: e -->\n";
        assert_eq!(words(text), 5);
    }

    #[test]
    fn every_topic_says_enough() {
        for (name, text) in TOPICS.iter().filter(|(name, _)| *name != "README.md") {
            let said = words(text);
            assert!(said >= 60, "{name}: {said} words besides headings, tables and notes");
        }
    }

    #[test]
    fn links_between_topics_lead_somewhere() {
        for (name, text) in TOPICS {
            for target in text.split("](").skip(1).filter_map(|rest| rest.split_once(')')).map(|(t, _)| t) {
                if !target.contains(':') {
                    assert!(TOPICS.iter().any(|(file, _)| *file == target), "{name}: {target}");
                }
            }
        }
    }
}
