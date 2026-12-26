//! Changes single lines of `config.toml` and leaves all the others as their owner
//! wrote them, with their comments and whatever else is there.
//!
//! What a line means is asked of the TOML reader, which says where each value
//! stands. Whoever calls this reads the result again before it is kept, so a file
//! written in a way this can't follow is refused and never spoiled.

use crate::voices::Net;
use std::ops::Range;
use toml::{
    Spanned, Value,
    de::{DeTable, DeValue},
};

/// Where a key belongs.
#[derive(Clone, Copy, PartialEq)]
pub enum Part {
    Top,
    Links,
    Limits,
}

const LINKS: &str = "links";
const LIMITS: &str = "limits";
const NETS: &str = "nets";

/// Set a key, or switch it off with a `#` in front, so that its line and the words
/// above it stay. A line that was switched off that way comes back.
pub fn put(text: &str, part: Part, key: &str, value: Option<Value>) -> Option<String> {
    let doc = DeTable::parse(text).ok()?;
    let top = doc.get_ref();
    let name = match part {
        Part::Top => None,
        Part::Links => Some(LINKS),
        Part::Limits => Some(LIMITS),
    };
    let table = match name {
        None => Some(top),
        Some(name) => find(top, name).and_then(|(_, v)| v.get_ref().as_table()),
    };
    if let Some((name, old)) = table.and_then(|t| find(t, key)) {
        return Some(match value {
            Some(value) => replaced(text, old.span(), &value.to_string()),
            None => switched_off(text, name.start..old.span().end),
        });
    }
    let Some(value) = value else { return Some(text.into()) };
    let headers = headers(text);
    let first = headers.first().map_or(text.len(), |h| h.start);
    let room = match name.map(|name| format!("[{name}]")) {
        None => 0..first,
        Some(title) => match headers.iter().position(|h| header_is(&text[h.clone()], &title)) {
            Some(n) => headers[n].end..headers.get(n + 1).map_or(text.len(), |h| h.start),
            None => return Some(with_block(text, text.len(), &format!("{title}\n{key} = {value}\n"))),
        },
    };
    let was_there = lines(text, room.clone()).find_map(|line| {
        let words = text[line.clone()].trim_start().strip_prefix('#')?.trim_start_matches('#').trim_start();
        words.strip_prefix(key)?.trim_start().strip_prefix('=')?;
        let back = replaced(text, line, words);
        // An example may be no more than words.
        DeTable::parse(&back).ok().and_then(|_| put(&back, part, key, Some(value.clone())))
    });
    if was_there.is_some() {
        return was_there;
    }
    // After what stands there already, before the words that belong to what comes next.
    let last = |t: &DeTable| t.iter().filter(|(k, _)| room.contains(&k.span().start)).map(|(_, v)| v.span().end).max();
    let at = table.and_then(last).map_or(room.start, |end| line_end(text, end));
    Some(with_line(text, at, &format!("{key} = {value}")))
}

/// Leave out those of a list that are not to be kept, and add these at its end.
pub fn put_list(text: &str, key: &str, keep: &[bool], add: &[String]) -> Option<String> {
    let doc = DeTable::parse(text).ok()?;
    let Some((_, list)) = find(doc.get_ref(), key) else {
        let all = Value::Array(add.iter().cloned().map(Value::String).collect());
        return put(text, Part::Top, key, Some(all));
    };
    let entries: Vec<Range<usize>> = list.get_ref().as_array()?.iter().map(Spanned::span).collect();
    if entries.len() != keep.len() {
        return None;
    }
    let mut out = text.to_owned();
    // From the end, so that the places further up stay right.
    let last = entries.iter().zip(keep).rev().find(|(_, keep)| **keep).map(|(at, _)| at.end);
    let new: Vec<String> = add.iter().map(|a| Value::String(a.clone()).to_string()).collect();
    let new = new.join(", ");
    for (at, keep) in entries.iter().zip(keep).rev() {
        if Some(at.end) == last && !new.is_empty() {
            out.insert_str(at.end, &format!(", {new}"));
        }
        if !keep {
            let rest = &out[at.end..];
            let comma = rest.len() - rest.trim_start().len();
            let end = if rest[comma..].starts_with(',') { at.end + comma + 1 } else { at.end };
            let space = out[end..].chars().take_while(|c| *c == ' ').count();
            out.replace_range(at.start..end + space, "");
        }
    }
    if last.is_none() && !new.is_empty() {
        let more = if out[list.span().start + 1..].trim_start().starts_with(']') { "" } else { "," };
        out.insert_str(list.span().start + 1, &format!("{new}{more}"));
    }
    Some(out)
}

/// Add a net at this place among the others.
pub fn add_net(text: &str, place: usize, net: &Net) -> Option<String> {
    let doc = DeTable::parse(text).ok()?;
    let nets = find(doc.get_ref(), NETS).and_then(|(name, v)| Some((name, v.get_ref().as_array()?)));
    let mut block = String::from("[[nets]]\n");
    for (key, value) in fields(net) {
        if let Some(value) = value {
            block += &format!("{key} = {value}\n");
        }
    }
    match nets {
        Some((_, all)) if place < all.len() => {
            let (_, next) = net_at(text, doc.get_ref(), place)?;
            Some(with_block(text, next.start, &block))
        }
        Some((_, all)) if !all.is_empty() => {
            let (_, last) = net_at(text, doc.get_ref(), all.len() - 1)?;
            Some(with_block(text, last.end, &block))
        }
        // An empty list in one line would stand in the way of the first.
        Some((name, _)) => {
            let (_, list) = find(doc.get_ref(), NETS)?;
            let text = switched_off(text, name.start..list.span().end);
            Some(with_block(&text, text.len(), &block))
        }
        None => Some(with_block(text, text.len(), &block)),
    }
}

/// Take a net out. The words above it stay, since they may be about all of them.
pub fn remove_net(text: &str, index: usize) -> Option<String> {
    let doc = DeTable::parse(text).ok()?;
    let (_, mut lines) = net_at(text, doc.get_ref(), index)?;
    if text[..lines.start].is_empty() || text[..lines.start].ends_with("\n\n") {
        lines.end += usize::from(text[lines.end..].starts_with('\n'));
    }
    Some(replaced(text, lines, ""))
}

/// Change only the lines of a net that say something else now.
pub fn change_net(text: &str, index: usize, old: &Net, new: &Net) -> Option<String> {
    let mut out = text.to_owned();
    for ((key, was), (_, now)) in fields(old).into_iter().zip(fields(new)) {
        if was == now {
            continue;
        }
        let doc = DeTable::parse(&out).ok()?;
        let (net, lines) = net_at(&out, doc.get_ref(), index)?;
        out = match (find(net, key), now) {
            (Some((_, value)), Some(now)) => replaced(&out, value.span(), &now.to_string()),
            (Some((name, value)), None) => {
                let whole = line_start(&out, name.start)..line_end(&out, value.span().end);
                replaced(&out, whole, "")
            }
            (None, Some(now)) => with_line(&out, lines.end, &format!("{key} = {now}")),
            (None, None) => continue,
        };
    }
    Some(out)
}

/// As they stand in the file. What says nothing new is left out.
fn fields(net: &Net) -> [(&'static str, Option<Value>); 7] {
    let minutes = Value::Integer(net.minutes.into());
    let days = net.days.iter().map(|d| Value::Integer((*d).into())).collect();
    [
        ("name", Some(Value::String(net.name.clone()))),
        ("freq_hz", Some(Value::Float(net.freq_hz))),
        ("within_hz", (net.within_hz != crate::voices::within_hz()).then_some(Value::Float(net.within_hz))),
        ("mode", net.mode.and_then(|m| Value::try_from(m).ok())),
        ("starts_min", net.starts_min.map(|m| Value::Integer(m.into()))),
        ("minutes", (net.starts_min.is_some() || net.minutes != crate::voices::minutes()).then_some(minutes)),
        ("days", (!net.days.is_empty()).then_some(Value::Array(days))),
    ]
}

/// A net under its own heading, and its lines from that on.
fn net_at<'a, 'i>(text: &str, top: &'a DeTable<'i>, index: usize) -> Option<(&'a DeTable<'i>, Range<usize>)> {
    let net = find(top, NETS)?.1.get_ref().as_array()?.get(index)?.get_ref().as_table()?;
    let first = net.iter().map(|(k, _)| k.span().start).min()?;
    let header = headers(text).into_iter().rfind(|h| h.end <= first)?;
    if !header_is(&text[header.clone()], "[[nets]]") {
        return None;
    }
    let end = net.iter().map(|(_, v)| v.span().end).max()?;
    Some((net, header.start..line_end(text, end)))
}

type Entry<'a, 'i> = (Range<usize>, &'a Spanned<DeValue<'i>>);

fn find<'a, 'i>(table: &'a DeTable<'i>, key: &str) -> Option<Entry<'a, 'i>> {
    table.iter().find(|(k, _)| k.get_ref() == key).map(|(k, v)| (k.span(), v))
}

/// The lines that begin with a bracket. One inside a list or a long text is taken for
/// a heading, too, which the reading afterwards finds out.
fn headers(text: &str) -> Vec<Range<usize>> {
    lines(text, 0..text.len()).filter(|l| text[l.clone()].trim_start().starts_with('[')).collect()
}

fn header_is(line: &str, name: &str) -> bool {
    let bare: String = line.split('#').next().unwrap_or_default().split_whitespace().collect();
    bare == name
}

/// Each with its end of line.
fn lines(text: &str, within: Range<usize>) -> impl Iterator<Item = Range<usize>> {
    let mut at = within.start;
    text[within].split_inclusive('\n').map(move |line| {
        at += line.len();
        at - line.len()..at
    })
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |n| n + 1)
}

fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |n| at + n + 1)
}

fn replaced(text: &str, at: Range<usize>, new: &str) -> String {
    format!("{}{new}{}", &text[..at.start], &text[at.end..])
}

fn switched_off(text: &str, at: Range<usize>) -> String {
    let whole = line_start(text, at.start)..line_end(text, at.end);
    let off: String = text[whole.clone()].split_inclusive('\n').map(|l| format!("# {l}")).collect();
    replaced(text, whole, &off)
}

fn with_line(text: &str, at: usize, line: &str) -> String {
    let before = if at > 0 && !text[..at].ends_with('\n') { "\n" } else { "" };
    replaced(text, at..at, &format!("{before}{line}\n"))
}

/// A few lines with room around them.
fn with_block(text: &str, at: usize, block: &str) -> String {
    let before = match &text[..at] {
        "" => "",
        all if all.ends_with("\n\n") => "",
        all if all.ends_with('\n') => "\n",
        _ => "\n\n",
    };
    let after = if text[at..].is_empty() || text[at..].starts_with('\n') { "" } else { "\n" };
    replaced(text, at..at, &format!("{before}{block}{after}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use cq_proto::Mode;

    const DEFAULTS: &str = include_str!("default-config.toml");

    fn read(text: &str) -> Config {
        Config::parse(text).unwrap_or_else(|e| panic!("{e:#} in {text}"))
    }
    fn word(s: &str) -> Option<Value> {
        Some(Value::String(s.into()))
    }
    fn net(name: &str) -> Net {
        let (days, mode) = (vec![1, 3], Some(Mode::Lsb));
        Net { name: name.into(), freq_hz: 3_905_000.0, within_hz: 500.0, mode, starts_min: Some(90), minutes: 45, days }
    }

    #[test]
    fn a_line_that_was_an_example_is_used_and_becomes_one_again() {
        let on = put(DEFAULTS, Part::Top, "speech", word("127.0.0.1:9000")).expect("edited");
        assert_eq!(on, DEFAULTS.replace("# speech = \"127.0.0.1:8178\"", "speech = \"127.0.0.1:9000\""));
        assert!(read(&on).speech.is_some());
        let off = put(&on, Part::Top, "speech", None).expect("edited");
        assert_eq!(off, DEFAULTS.replace("8178", "9000"), "its words are still there");
        let control = put(&off, Part::Links, "control", word("0.0.0.0:4532")).expect("edited");
        let sound = put(&control, Part::Links, "sound", Some(Value::Boolean(true))).expect("edited");
        let links = read(&sound).links;
        assert!(links.control.is_some() && links.raw.is_none() && links.sound);
        assert_eq!(sound.lines().count(), DEFAULTS.lines().count());
    }

    #[test]
    fn what_stands_beside_a_value_stays() {
        let old =
            "a_line_from_later = [1, 2]\nchat = true   # the club wanted it\n\n# About limits.\n[limits]\nx = 1\n";
        assert_eq!(
            put(old, Part::Top, "chat", Some(Value::Boolean(false))).expect("edited"),
            old.replace("true ", "false ")
        );
        let new = put(old, Part::Links, "raw", word("127.0.0.1:1")).expect("edited");
        assert_eq!(new, format!("{old}\n[links]\nraw = \"127.0.0.1:1\"\n"));
        // A new line goes before the words about the next part.
        let speech = put(old, Part::Top, "speech", word("x")).expect("edited");
        assert_eq!(speech, old.replace("wanted it\n", "wanted it\nspeech = \"x\"\n"));
        assert_eq!(put("", Part::Top, "chat", Some(Value::Boolean(true))).expect("edited"), "chat = true\n");
        assert_eq!(put("x = 1", Part::Top, "y", Some(Value::Boolean(true))).expect("edited"), "x = 1\ny = true\n");
        assert_eq!(put(old, Part::Top, "speech", None).expect("nothing to do"), old);
    }

    #[test]
    fn lists_keep_their_form_and_comments() {
        let old = "p = [\n  \"a\", # the first\n  \"b\" # the second\n]\n";
        let edit = |text: &str, keep: &[bool], add: &[&str]| {
            let add: Vec<String> = add.iter().map(|a| (*a).into()).collect();
            let new = put_list(text, "p", keep, &add).expect("edited");
            let doc: toml::Table = new.parse().unwrap_or_else(|e| panic!("{e} in {new}"));
            let all = doc["p"].as_array().expect("a list").iter().map(|v| v.as_str().expect("a word").to_owned());
            (all.collect::<Vec<_>>().join(" "), new)
        };
        for (keep, add, want) in [
            ([true, true], vec!["c", "d"], "a b c d"),
            ([true, false], vec!["c"], "a c"),
            ([false, true], vec!["c"], "b c"),
            ([false, false], vec!["c"], "c"),
            ([false, false], vec![], ""),
            ([true, false], vec![], "a"),
        ] {
            let (all, text) = edit(old, &keep, &add);
            assert_eq!(all, want, "{text}");
            assert!(text.contains("# the first") && text.contains("# the second"), "{text}");
        }
        assert_eq!(edit("p = [] # none\n", &[], &["x\"y", "z"]).1, "p = ['x\"y', \"z\"] # none\n");
        assert_eq!(edit("p = [\"a\", \"b\"]\n", &[false, true], &[]).1, "p = [\"b\"]\n");
        assert_eq!(edit("q = 1\n", &[], &["x"]).1, "q = 1\np = [\"x\"]\n");
        assert_eq!(put_list(old, "p", &[true], &[]), None, "it isn't the list that was read");
    }

    #[test]
    fn nets_come_change_and_go() {
        let one = add_net(DEFAULTS, 9, &net("One")).expect("edited");
        assert!(one.starts_with(DEFAULTS), "everything else is as it was");
        assert_eq!(read(&one).nets, [net("One")]);
        // Someone writes about it by hand.
        let one = one.replace("[[nets]]\nname = \"One\"", "# Ours.\n[[nets]] # yes\nname = \"One\" # the first");
        let two = add_net(&one, 9, &net("Two")).expect("edited");
        let mut other = Net { mode: None, starts_min: None, days: vec![], name: "A \"b\"".into(), ..net("") };
        other.minutes = 60;
        let changed = change_net(&two, 0, &net("One"), &other).expect("edited");
        assert_eq!(read(&changed).nets, [other.clone(), net("Two")]);
        assert!(changed.contains("# Ours.\n[[nets]] # yes\n") && changed.contains("# the first"), "{changed}");
        let back = change_net(&changed, 0, &other, &net("One")).expect("edited");
        assert_eq!(read(&back).nets, [net("One"), net("Two")]);
        let gone = remove_net(&back, 0).expect("edited");
        assert_eq!(read(&gone).nets, [net("Two")]);
        assert!(gone.contains("# Ours."));
        assert_eq!(read(&remove_net(&gone, 0).expect("edited")).nets, []);
        assert_eq!(remove_net(&gone, 7), None);
    }

    #[test]
    fn a_form_it_does_not_know_is_not_spoiled() {
        let inline = "nets = [{ name = \"x\", freq_hz = 1.0 }]\n[limits]\n";
        assert_eq!(remove_net(inline, 0), None);
        assert_eq!(add_net(inline, 9, &net("One")), None);
        let empty = add_net("nets = [] # none yet\n", 9, &net("One")).expect("edited");
        assert!(empty.starts_with("# nets = [] # none yet\n\n[[nets]]\n"), "{empty}");
        assert_eq!(put("not toml", Part::Top, "chat", None), None);
    }
}
