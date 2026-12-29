//! Reads what a site sent as its list. Whoever wrote it is as hostile as a browser: entries
//! are taken one by one, so that a bad one spoils nothing, and nothing of the site is used
//! that wasn't checked.

use super::Entry;
use crate::elsewhere::{
    clean,
    dial::Address,
    list::{Kind, Place, pasted},
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// Entries taken from one list.
pub const MOST: usize = 3000;
/// And at one host.
const MOST_AT_ONE_HOST: usize = 20;
const LONGEST_NAME: usize = 40;
const LONGEST_NOTE: usize = 60;

/// Gives every element of the array that `name` is set to in this script, each as JSON.
/// Commas before a closing bracket are left out. None if there is no such array or its end is
/// missing, and then what was given is worth nothing.
pub fn each_element(text: &str, name: &str, mut take: impl FnMut(&str)) -> Option<()> {
    let after = &text[text.find(name)? + name.len()..];
    let list = after.trim_start_matches(|c: char| c.is_whitespace() || c == '=').strip_prefix('[')?;
    let (mut element, mut depth) = (String::new(), 0_usize);
    let (mut in_words, mut is_escaped, mut comma) = (false, false, false);
    for c in list.chars() {
        if in_words {
            in_words = is_escaped || c != '"';
            is_escaped = !is_escaped && c == '\\';
            element.push(c);
            continue;
        }
        let ends = matches!(c, ']' | '}');
        if (c == ',' || ends) && depth == 0 {
            if !element.trim().is_empty() {
                take(&element);
            }
            element.clear();
            match c {
                ',' => continue,
                ']' => return Some(()),
                _ => return None,
            }
        }
        if ends {
            (comma, depth) = (false, depth - 1);
        } else if comma && !c.is_whitespace() {
            // It was none too many.
            element.push(',');
            comma = false;
        }
        match c {
            ',' => {
                comma = true;
                continue;
            }
            '"' => in_words = true,
            '[' | '{' => depth += 1,
            _ => {}
        }
        element.push(c);
    }
    None
}

/// All that `one` finds in the elements. It gives None for one it can't read. None if this is
/// no list, or not one of its elements can be read.
pub fn read(text: &str, name: &str, one: impl Fn(&Value) -> Option<Vec<Entry>>) -> Option<Vec<Entry>> {
    let mut entries: Vec<Entry> = Vec::new();
    let (mut ids, mut at_host) = (HashSet::new(), HashMap::<String, usize>::new());
    let (mut is_empty, mut is_good) = (true, false);
    each_element(text, name, |element| {
        is_empty = false;
        if entries.len() == MOST {
            return;
        }
        let found = serde_json::from_str(element).ok().and_then(|element| one(&element));
        is_good |= found.is_some();
        for entry in found.into_iter().flatten() {
            if entries.len() == MOST || !ids.insert(entry.place.id.clone()) {
                continue;
            }
            let there = at_host.entry(entry.place.host.clone()).or_default();
            *there += 1;
            if *there <= MOST_AT_ONE_HOST {
                entries.push(entry);
            }
        }
    })?;
    (is_good || is_empty).then_some(entries)
}

/// Where a receiver is, if its page is the whole site and may be reached.
pub fn address(url: &str) -> Option<Address> {
    let site = url.trim().split_once("://")?.1;
    if site.strip_suffix('/').unwrap_or(site).contains(['/', '?', '#', '@', '\\']) {
        return None;
    }
    let parts = pasted(url).ok()?;
    let secure = parts.secure?;
    Address::new(parts.host, parts.port.unwrap_or(if secure { 443 } else { 80 }), secure).ok()
}

/// Whether somebody could have a receiver there. Lists write 0, 0 where they know no place.
pub fn is_somewhere((lat, lon): (f64, f64)) -> bool {
    (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon) && (lat, lon) != (0.0, 0.0)
}

/// `names` in the order in which they are wanted.
pub fn place(kind: Kind, address: &Address, names: &[&str]) -> Place {
    let name = names.iter().map(|name| short(name, LONGEST_NAME)).find(|name| !name.is_empty());
    let host = address.host().to_string();
    let mut place = Place {
        id: String::new(),
        name: name.unwrap_or_else(|| short(&host, LONGEST_NAME)),
        kind,
        host,
        port: address.port(),
        secure: address.is_secure(),
    };
    place.id = place.site_id();
    place
}

pub fn note(words: &str) -> String {
    short(words, LONGEST_NOTE)
}

fn short(words: &str, letters: usize) -> String {
    clean(words).chars().take(letters).collect::<String>().trim_end().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn elements(text: &str) -> Option<Vec<String>> {
        let mut all = Vec::new();
        each_element(text, "var list", |one| all.push(one.trim().into())).map(|()| all)
    }

    #[test]
    fn an_array_is_cut_into_its_elements() {
        for (text, want) in [
            ("var list = [];", &[] as &[&str]),
            ("// a [comment]\nvar list =\n[\n\t{\"a\":\"1\",\n\t},\n]\n;", &["{\"a\":\"1\"\n\t}"]),
            (
                r#"var list=[{"a":[1,2,],"b":"x"},5,"six",]; var other = [7]"#,
                &[r#"{"a":[1,2],"b":"x"}"#, "5", "\"six\""],
            ),
            // What stands in words is left alone.
            (r#"var list = [{"a":",]"},{"b":"\",}\\"}]"#, &[r#"{"a":",]"}"#, r#"{"b":"\",}\\"}"#]),
        ] {
            assert_eq!(
                elements(text).as_deref(),
                Some(want.iter().map(|w| w.to_string()).collect::<Vec<_>>().as_slice())
            );
        }
        for none in [
            "",
            "var other = [1]",
            "var list",
            "var list = null; var other = [1]",
            "var list = [1, 2",
            "var list = [{\"a\":\"1\"}, {\"a\":\"",
            "var list = [{\"a\":[1}]",
            "var list = [1}",
        ] {
            assert_eq!(elements(none), None, "{none}");
        }
        let deep = format!("var list = [{}{},5]", "[".repeat(100_000), "]".repeat(100_000));
        assert_eq!(elements(&deep).map(|all| all.len()), Some(2));
    }

    #[test]
    fn only_whole_public_sites_are_addresses() {
        for (url, link) in [
            ("http://a.receiver.example:8073/", "http://a.receiver.example:8073/"),
            ("http://a.receiver.example:8073", "http://a.receiver.example:8073/"),
            // Without a port it is that of the scheme, not the one an owner means who types none.
            ("http://A.Receiver.Example/", "http://a.receiver.example/"),
            ("https://a.receiver.example/", "https://a.receiver.example/"),
            ("HTTPS://a.receiver.example:8443", "https://a.receiver.example:8443/"),
        ] {
            assert_eq!(address(url).map(|a| a.link()).as_deref(), Some(link), "{url}");
        }
        for bad in [
            "",
            "a.receiver.example:8073",
            "javascript:alert(1)",
            "ftp://a.receiver.example/",
            "http://a.receiver.example/sdr/",
            "http://a.receiver.example//",
            "http://a.receiver.example/?key=1",
            "http://a.receiver.example/#freq=7100000",
            "http://a.receiver.example?x",
            "http://me:secret@a.receiver.example/",
            "http://a.receiver.example\\@b.receiver.example/",
            "http://a.receiver.example:22/",
            "http://a.receiver.example:99999/",
            "https://a.receiver.example:80/",
            "http://127.0.0.1:8073/",
            "http://192.168.1.5:8073/",
            "http://[::ffff:10.0.0.1]:8073/",
            "http://radio.local:8073/",
            "http://1234.proxy.kiwisdr.com/",
            "http://1234.PROXY2.kiwisdr.com.:8073/",
        ] {
            assert_eq!(address(bad), None, "{bad}");
        }
    }

    #[test]
    fn names_are_one_short_line() {
        let address = address("http://a.receiver.example/").expect("good");
        let name = |names: &[&str]| place(Kind::KiwiSdr, &address, names).name;
        assert_eq!(name(&[" <b>Pond</b>\n\u{202e}x ", "other"]), "<b>Pond</b> x");
        assert_eq!(name(&["\u{200b} \t", "Pond"]), "Pond");
        assert_eq!(name(&["", ""]), "a.receiver.example");
        assert_eq!(name(&[&"\u{fc}".repeat(10_000)]).chars().count(), 40);
        assert_eq!(note(&"x".repeat(10_000)).len(), 60);
        let place = place(Kind::KiwiSdr, &address, &["Pond"]);
        assert!(place.is_picked() && place.id == place.site_id());
    }

    #[test]
    fn a_position_is_on_the_earth() {
        assert!(is_somewhere((-90.0, 180.0)) && is_somewhere((0.0, 1.0)));
        for bad in [(0.0, 0.0), (90.1, 0.0), (0.0, -180.1), (f64::NAN, 1.0), (1.0, f64::INFINITY)] {
            assert!(!is_somewhere(bad), "{bad:?}");
        }
    }

    #[test]
    fn there_is_an_end_to_a_list() {
        let one = |host: String| {
            let address = address(&format!("http://{host}/")).expect("good");
            let place = place(Kind::KiwiSdr, &address, &[]);
            Some(vec![Entry { place, lat: 1.0, lon: 1.0, note: String::new(), free: None, most: None, hears: None }])
        };
        let numbers = |n: usize| {
            let all: Vec<String> = (0..n).map(|n| n.to_string()).collect();
            format!("var list = [{}]", all.join(","))
        };
        let read =
            |n, host: &dyn Fn(&Value) -> String| read(&numbers(n), "var list", |v| one(host(v))).expect("read").len();
        assert_eq!(read(MOST + 5, &|n| format!("r{n}.receiver.example")), MOST);
        assert_eq!(read(30, &|n| format!("a.receiver.example:{}", 8000 + n.as_u64().expect("a number"))), 20);
        assert_eq!(read(30, &|_| "a.receiver.example".into()), 1, "the same one again");
    }
}
