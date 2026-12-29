//! The list of linkfanel.net, for KiwiSDR: a script with all there are, all values in quotes.

use super::{Entry, reading};
use crate::elsewhere::{bands::Span, list::Kind};
use serde_json::Value;

pub fn read(text: &str) -> Option<Vec<Entry>> {
    reading::read(text, "var kiwisdr_com", |receiver| Some(one(receiver)?.into_iter().collect()))
}

/// Some(None) for one that we leave alone.
fn one(receiver: &Value) -> Option<Option<Entry>> {
    let text = |name: &str| receiver[name].as_str().map(str::trim);
    let url = text("url")?;
    let at = pair(text("gps")?.strip_prefix('(')?.strip_suffix(')')?, ',').filter(|at| reading::is_somewhere(*at))?;
    let hears = pair(text("bands")?, '-').filter(|(low, high)| 0.0 <= *low && low < high && high.is_finite())?;
    let is_on = text("offline")? == "no" && text("status")? == "active";
    // How many listeners its owner lets in with other programs. Not saying so is no yes.
    let lets_us_in = text("ext_api").and_then(|n| n.parse::<u32>().ok()).is_some_and(|n| n >= 1);
    // With a converter in front it would be tuned to something else.
    let is_direct = text("freq_offset").and_then(|hz| hz.parse::<f64>().ok()) == Some(0.0);
    if !(is_on && lets_us_in && is_direct) {
        return Some(None);
    }
    let Some(address) = reading::address(url) else { return Some(None) };
    let count = |name: &str| text(name)?.parse::<u16>().ok();
    let most = count("users_max").filter(|most| *most > 0);
    let free = most.zip(count("users")).map(|(most, users)| most.saturating_sub(users));
    let place = reading::place(Kind::KiwiSdr, &address, &[text("name").unwrap_or_default()]);
    let note = reading::note(text("antenna").unwrap_or_default());
    Some(Some(Entry { place, lat: at.0, lon: at.1, note, free, most, hears: Some(hears) }))
}

fn pair(text: &str, between: char) -> Option<Span> {
    let (one, other) = text.split_once(between)?;
    Some((one.trim().parse().ok()?, other.trim().parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn good() -> Value {
        json!({
            "status": "active", "offline": "no", "name": "Canyon Pond", "bands": "10000-30000000",
            "freq_offset": "0.000", "users": "6", "users_max": "8", "ext_api": "4",
            "gps": "(41.200000, -81.600000)", "antenna": "Inverted V, 12 m high",
            "url": "http://pond.receiver.example:8073",
        })
    }

    fn with(name: &str, value: Value) -> Value {
        let mut receiver = good();
        receiver[name] = value;
        receiver
    }

    /// As the site writes it, with a comma too many everywhere.
    fn script(all: &[Value]) -> String {
        let all: Vec<String> = all.iter().map(|one| one.to_string().replace("\"}", "\",\n}") + ",").collect();
        format!("// Made from [somewhere]\n\nvar kiwisdr_com =\n[\n{}\n]\n;\n", all.join("\n"))
    }

    #[test]
    fn those_that_let_programs_in_are_taken() {
        let entries = read(&script(&[good()])).expect("a list");
        let [Entry { place, lat, lon, note, free, most, hears }] = entries.as_slice() else { panic!("{entries:?}") };
        assert_eq!((*lat, *lon, *free, *most), (41.2, -81.6, Some(2), Some(8)), "latitude first");
        assert_eq!((note.as_str(), *hears), ("Inverted V, 12 m high", Some((1e4, 3e7))));
        assert_eq!(
            (place.kind, place.name.as_str(), place.host.as_str()),
            (Kind::KiwiSdr, "Canyon Pond", "pond.receiver.example")
        );
        assert_eq!((place.port, place.secure), (8073, false));
        for (name, value) in [
            ("offline", json!("yes")),
            ("status", json!("inactive")),
            ("ext_api", json!("0")),
            ("ext_api", json!("-1")),
            ("ext_api", json!("")),
            ("ext_api", json!(4)),
            ("ext_api", json!(null)),
            ("freq_offset", json!("10.000")),
            ("freq_offset", json!("-0.010")),
            ("freq_offset", json!("nan")),
            ("freq_offset", json!(null)),
            ("url", json!("http://1234.proxy.kiwisdr.com")),
            ("url", json!("http://192.168.1.2:8073")),
            ("url", json!("http://pond.receiver.example:8073/admin")),
        ] {
            assert_eq!(read(&script(&[with(name, value.clone())])), Some(Vec::new()), "{name} {value}");
        }
        for (users, most, want) in [
            ("8", "8", (Some(0), Some(8))),
            ("9", "8", (Some(0), Some(8))),
            ("-1", "8", (None, Some(8))),
            ("1", "99999", (None, None)),
            ("0", "0", (None, None)),
        ] {
            let mut receiver = with("users", json!(users));
            receiver["users_max"] = json!(most);
            let entries = read(&script(&[receiver])).expect("a list");
            assert_eq!((entries[0].free, entries[0].most), want, "{users} of {most}");
        }
    }

    #[test]
    fn a_bad_one_spoils_nothing() {
        let mut bad = vec![json!(5), json!("x"), json!(null), json!({})];
        for (name, value) in [
            ("gps", json!("(0.0, 0.0)")),
            ("gps", json!("(nan, 5)")),
            ("gps", json!("(91, 5)")),
            ("gps", json!("41.2, -81.6")),
            ("gps", json!(41.2)),
            ("bands", json!("all")),
            ("bands", json!("30000000-0")),
            ("bands", json!("0-inf")),
            ("bands", json!("nan-5")),
            ("url", json!(null)),
            ("offline", json!(0)),
        ] {
            bad.push(with(name, value));
        }
        assert_eq!(read(&script(&bad)), None, "nothing of it can be read");
        bad.insert(3, good());
        assert_eq!(read(&script(&bad)).expect("a list").len(), 1);
        assert_eq!(read(&script(&[])), Some(Vec::new()));
        let whole = script(&[good(), good()]);
        assert_eq!(read(&whole[..whole.len() - 6]), None, "cut");
    }
}
