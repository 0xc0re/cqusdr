//! Lists of repeaters the owner has as a file: CSV as CHIRP and the common
//! repeater directories export it. Columns are known by their names, so other
//! tables with a heading work too. Nothing is fetched from anywhere, and nothing
//! is kept until the owner has seen it.

use crate::{
    bookmarks::{self, Bookmark},
    hub::Hub,
    people::Right,
    place::Place,
    settings,
};
use axum::{
    Json,
    extract::{Request, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use std::{collections::HashSet, sync::Arc};

const MOST_BYTES: usize = 4 << 20;
const MOST_ROWS: usize = 50_000;
const MOST_COLUMNS: usize = 100;
/// Bytes of a cell that are kept. No name, place or number is longer.
const LONGEST_CELL: usize = 1000;
/// The heading may come after some lines about where the file is from.
const HEADING_WITHIN: usize = 10;

/// What a file would add.
#[derive(Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "RepeatersPreview"))]
pub struct Preview {
    /// The nearest first, or by frequency when no places are known.
    pub found: Vec<Bookmark>,
    /// Lines with no usable frequency or mode.
    pub left_out: usize,
    /// Those there already.
    pub known: usize,
    /// More than there is room for among the bookmarks.
    pub too_many: usize,
    /// Whether the file says where they are, but the station's own place is not known.
    pub needs_grid: bool,
}

/// Which column holds what.
#[derive(Default)]
struct Columns {
    freq: Option<usize>,
    /// The names of units in the heading: "Frequency (kHz)".
    unit_hz: Option<f64>,
    names: Vec<usize>,
    places: Vec<usize>,
    lat: Option<usize>,
    lon: Option<usize>,
    grid: Option<usize>,
    km: Option<usize>,
    miles: Option<usize>,
    mode: Option<usize>,
    /// Columns that say yes or no to one mode, and what that mode is here.
    flags: Vec<(usize, &'static str)>,
}

/// Names of columns as different programs write them, in small letters and digits only.
const FREQ: &[&str] = &[
    "outputfreq",
    "outputfrequency",
    "output",
    "frequency",
    "freq",
    "rxfreq",
    "rxfrequency",
    "receivefrequency",
    "receive",
    "rx",
    "downlink",
    "downlinkfreq",
    "frequencymhz",
    "outputmhz",
    "freqmhz",
    "rxmhz",
    "outputfreqmhz",
    "frequencykhz",
    "freqkhz",
    "frequencyhz",
    "freqhz",
];
const NAME: &[&str] = &[
    "callsign",
    "call",
    "repeatercall",
    "repeatercallsign",
    "name",
    "channelname",
    "alphatag",
    "repeater",
    "repeatername",
];
const PLACE: &[&str] =
    &["nearestcity", "locationnearestcity", "city", "town", "qth", "location", "place", "site", "landmark"];
const MODE: &[&str] = &["mode", "modes", "modulation", "type", "emission", "operatingmode"];
const FLAGS: &[(&str, &str)] = &[
    ("fmanalog", "FM"),
    ("analog", "FM"),
    ("fm", "FM"),
    ("dstar", "D-Star"),
    ("dmr", "DMR"),
    ("systemfusion", "Fusion"),
    ("fusion", "Fusion"),
    ("c4fm", "Fusion"),
    ("ysf", "Fusion"),
    ("apcop25", "P25"),
    ("p25", "P25"),
    ("nxdn", "NXDN"),
    ("m17", "M17"),
    ("tetra", "TETRA"),
];
/// The page's name for what a file calls a mode. A repeater with several is listed by the first of these.
const MODES: &[(&[&str], &str)] = &[
    (&["fm", "nfm", "analog", "fmanalog", "fmn", "auto"], "FM"),
    (&["dv", "dstar"], "D-Star"),
    (&["dmr", "mototrbo"], "DMR"),
    (&["dn", "c4fm", "ysf", "fusion", "systemfusion"], "Fusion"),
    (&["p25", "apcop25", "apco25"], "P25"),
    (&["nxdn"], "NXDN"),
    (&["m17"], "M17"),
    (&["tetra"], "TETRA"),
    (&["am", "nam"], "AM"),
    (&["usb"], "USB"),
    (&["lsb"], "LSB"),
    (&["cw", "cwr"], "CW"),
    (&["wfm"], "WFM"),
];

fn plain(text: &str) -> String {
    text.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

impl Columns {
    fn of(heading: &[String]) -> Option<Self> {
        let titles: Vec<String> = heading.iter().map(|h| plain(h)).collect();
        // In the order of the list, which begins with what is surest.
        let find = |names: &[&str]| names.iter().find_map(|n| titles.iter().position(|t| t == n));
        let all = |names: &[&str]| -> Vec<usize> {
            names.iter().filter_map(|n| titles.iter().position(|t| t == n)).collect()
        };
        let freq = find(FREQ)?;
        let unit_hz = match &titles[freq] {
            t if t.ends_with("mhz") => Some(1e6),
            t if t.ends_with("khz") => Some(1e3),
            t if t.ends_with("hz") => Some(1.0),
            _ => None,
        };
        Some(Self {
            freq: Some(freq),
            unit_hz,
            names: all(NAME),
            places: all(PLACE),
            lat: find(&["latitude", "lat"]),
            lon: find(&["longitude", "long", "lon", "lng"]),
            grid: find(&["gridsquare", "grid", "locator", "maidenhead", "qthlocator", "qra"]),
            km: find(&["distancekm", "km"]),
            miles: find(&["distancemiles", "distancemi", "miles"]),
            mode: find(MODE),
            flags: FLAGS.iter().filter_map(|(t, mode)| Some((titles.iter().position(|h| h == t)?, *mode))).collect(),
        })
    }

    fn mode(&self, row: &[String]) -> Option<&'static str> {
        let cell = |i: usize| row.get(i).map_or("", |c| c.trim());
        if let Some(said) = self.mode.map(cell).filter(|m| !m.is_empty()) {
            // "FM DMR", "Analog/D-Star".
            let words: Vec<String> =
                said.split([' ', '/', ',', ';', '|', '+', '&']).map(plain).chain([plain(said)]).collect();
            return MODES.iter().find(|(theirs, _)| words.iter().any(|w| theirs.contains(&w.as_str()))).map(|m| m.1);
        }
        let yes = |i: usize| {
            let said = plain(cell(i));
            !(said.is_empty() || ["no", "n", "0", "false", "none", "off"].contains(&said.as_str()))
        };
        if let Some((_, mode)) = self.flags.iter().find(|(i, _)| yes(*i)) {
            return Some(mode);
        }
        // Nothing said and nothing to say it with: a list of repeaters is one of FM.
        self.flags.is_empty().then_some("FM")
    }

    fn frequency(&self, row: &[String]) -> Option<f64> {
        let said = row.get(self.freq?)?.trim().trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == ' ');
        // "145,500" is how much of the world writes 145.500. Two commas are thousands.
        let text = if said.contains('.') || said.matches(',').count() != 1 {
            said.replace(',', "")
        } else {
            said.replace(',', ".")
        };
        let number: f64 = text.parse().ok().filter(|n: &f64| n.is_finite() && *n > 0.0)?;
        let unit = self.unit_hz.unwrap_or(match number {
            n if text.contains('.') || n < 3000.0 => 1e6,
            n if n < 1e6 => 1e3,
            _ => 1.0,
        });
        // Files round to a few digits of a MHz; whole Hz are enough.
        Some((number * unit).round())
    }

    fn name(&self, row: &[String], freq_hz: f64) -> String {
        let cell = |i: &usize| row.get(*i).map(|c| c.trim()).filter(|c| !c.is_empty());
        let name = self.names.iter().find_map(cell);
        // CHIRP's "Location" is the number of a memory.
        let place = self.places.iter().filter_map(cell).find(|p| p.chars().any(char::is_alphabetic));
        let words: Vec<&str> = name.into_iter().chain(place.filter(|p| Some(*p) != name)).collect();
        let words = words.join(" ");
        let tidy: String = words.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        let tidy = tidy.split_whitespace().collect::<Vec<_>>().join(" ");
        let short: String = tidy.chars().take(bookmarks::LONGEST_NAME).collect();
        if short.is_empty() { format!("{:.4} MHz", freq_hz / 1e6) } else { short.trim_end().into() }
    }

    fn place(&self, row: &[String]) -> Option<Place> {
        let cell = |i: Option<usize>| row.get(i?).map(|c| c.trim()).filter(|c| !c.is_empty());
        let degrees = |i| cell(i)?.replace(',', ".").parse::<f64>().ok();
        let point = degrees(self.lat).zip(degrees(self.lon)).filter(|p| *p != (0.0, 0.0));
        point.and_then(|(lat, lon)| Place::new(lat, lon)).or_else(|| Place::of_grid(cell(self.grid)?))
    }

    /// From the station, or as the file says itself.
    fn km(&self, row: &[String], station: Option<Place>) -> Option<u16> {
        let own = station.zip(self.place(row)).map(|(here, there)| here.km_to(there));
        let said = |i: Option<usize>| row.get(i?)?.trim().parse::<f64>().ok().filter(|d| (0.0..=20_100.0).contains(d));
        let km = own.or_else(|| said(self.km)).or_else(|| Some(said(self.miles)? * 1.609_344))?;
        Some(km.round() as u16)
    }
}

/// Read a table with a heading. The error is for the owner.
pub fn preview(text: &str, station: Option<Place>, have: &[Bookmark]) -> Result<Preview, String> {
    let text = text.trim_start_matches('\u{feff}');
    let start = text.lines().take(HEADING_WITHIN).enumerate().find_map(|(skip, line)| {
        let by = [',', ';', '\t'].into_iter().max_by_key(|c| line.matches(*c).count())?;
        let columns = Columns::of(rows(line, by).next().as_deref()?)?;
        // One word alone is no table.
        line.contains(by).then_some((skip, by, columns))
    });
    let (skip, by, columns) =
        start.ok_or("That file has no table of repeaters: its first lines name no column with a frequency.")?;
    let body = text.split_inclusive('\n').skip(skip + 1).map(str::len).sum::<usize>();
    let body = &text[text.len() - body..];

    let (mut found, mut left_out, mut known) = (Vec::new(), 0, 0);
    let (mut lines, mut places, square) = (0, 0, station.map(Place::middle_of_square));
    let mut seen: HashSet<(u64, String)> = have.iter().map(|b| (b.freq_hz as u64, b.name.clone())).collect();
    for row in rows(body, by) {
        lines += 1;
        if lines > MOST_ROWS {
            return Err(format!("That file has more than {MOST_ROWS} lines. Export a smaller area."));
        }
        let (Some(freq_hz), Some(mode)) = (columns.frequency(&row), columns.mode(&row)) else {
            left_out += 1;
            continue;
        };
        places += usize::from(columns.place(&row).is_some());
        let name = columns.name(&row, freq_hz);
        let bookmark =
            Bookmark { name, freq_hz, mode: mode.into(), km: columns.km(&row, station), folder: None, note: None };
        let roughly = square.zip(columns.place(&row)).map_or(u32::MAX, |(here, there)| here.km_to(there) as u32);
        if bookmark.check().is_err() {
            left_out += 1;
        } else if seen.insert((freq_hz as u64, bookmark.name.clone())) {
            found.push((roughly, bookmark));
        } else {
            known += 1;
        }
    }
    let room = bookmarks::MOST.saturating_sub(have.len());
    let too_many = found.len().saturating_sub(room);
    // Everyone sees which bookmarks there are. Chosen by the exact distance, they would tell where the station is.
    found.sort_by_key(|(roughly, b)| (*roughly, b.freq_hz as u64));
    found.truncate(room);
    let mut found: Vec<Bookmark> = found.into_iter().map(|(_, b)| b).collect();
    found.sort_by_key(|b| (b.km.unwrap_or(u16::MAX), b.freq_hz as u64));
    Ok(Preview { found, left_out, known, too_many, needs_grid: station.is_none() && places > 0 })
}

/// The rows of a table, with "quoted, cells" and "" for a quote inside one. Empty lines are left out.
pub(crate) fn rows(text: &str, by: char) -> impl Iterator<Item = Vec<String>> {
    let mut rest = text.chars().peekable();
    std::iter::from_fn(move || {
        loop {
            rest.peek()?;
            let (mut row, mut cell, mut quoted) = (Vec::new(), String::new(), false);
            // Only blanks so far, so a quote still begins the cell.
            let mut blank = true;
            let keep = |cell: &mut String, c: char| {
                if cell.len() < LONGEST_CELL {
                    cell.push(c);
                }
            };
            loop {
                match rest.next() {
                    Some('"') if quoted && rest.peek() == Some(&'"') => {
                        rest.next();
                        blank = false;
                        keep(&mut cell, '"');
                    }
                    Some('"') if quoted || blank => quoted = !quoted,
                    None | Some('\n') if !quoted || rest.peek().is_none() => break,
                    None => break,
                    Some(c) if c == by && !quoted => {
                        if row.len() < MOST_COLUMNS {
                            row.push(std::mem::take(&mut cell));
                        }
                        cell.clear();
                        blank = true;
                    }
                    Some('\r') => {}
                    Some(c) => {
                        blank &= c.is_whitespace();
                        keep(&mut cell, c);
                    }
                }
            }
            row.push(cell);
            if row.iter().any(|c| !c.trim().is_empty()) {
                return Some(row);
            }
        }
    })
}

/// Shows what a file would add. The page then adds what the owner wants, as it adds any bookmark.
pub async fn read(State(hub): State<Arc<Hub>>, request: Request) -> Response {
    let headers = request.headers().clone();
    let body = match settings::body_for(&hub, request, MOST_BYTES, Right::EditBookmarks).await {
        Ok(body) => body,
        Err(no) => return no.into_response(),
    };
    // It works on even when whoever sent the file has gone.
    let Ok(turn) = hub.reading_repeaters.clone().try_acquire_owned() else {
        return (StatusCode::TOO_MANY_REQUESTS, "Another file is being read. Try again in a moment.").into_response();
    };
    // Three exact distances to places of one's choice would tell a helper where the station is.
    let near = |p: Place| if settings::owner(&hub, &headers).is_ok() { p } else { p.middle_of_square() };
    let (station, have) = (hub.workshop.reports.station().place().map(near), hub.bookmarks());
    // A large file takes a moment, which nobody else should wait for.
    let read = move || {
        let _turn = turn;
        preview(&String::from_utf8_lossy(&body), station, &have)
    };
    let result = tokio::task::spawn_blocking(read).await;
    match result {
        Ok(Ok(preview)) => Json(preview).into_response(),
        Ok(Err(why)) => (StatusCode::UNPROCESSABLE_ENTITY, why).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "That file could not be read.").into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: Option<Place> = Some(Place { lat: 42.5, lon: -71.0 });

    fn list(text: &str) -> Vec<(String, f64, String, Option<u16>)> {
        let found = preview(text, HERE, &[]).expect("a table").found;
        found.into_iter().map(|l| (l.name, l.freq_hz, l.mode, l.km)).collect()
    }

    // Call signs in these examples belong to nobody.
    #[test]
    fn reads_what_chirp_writes() {
        let text = "Location,Name,Frequency,Duplex,Offset,Tone,rToneFreq,cToneFreq,DtcsCode,DtcsPolarity,Mode,TStep,Skip,Comment,URCALL,RPT1CALL,RPT2CALL,DVCODE\r\n\
            0,HILL,146.940000,-,0.600000,Tone,100.0,88.5,023,NN,FM,5.00,,\"On the hill, north\",,,,\r\n\
            1,,443.100000,+,5.000000,,88.5,88.5,023,NN,NFM,5.00,,,,,,\r\n\
            2,DIGI,145.140000,-,0.600000,,88.5,88.5,023,NN,DV,5.00,,,,,,\r\n\
            3,ODD,1.0,,,,,,,,FSK,,,,,,,\r\n";
        assert_eq!(
            list(text),
            [
                ("DIGI".into(), 145.14e6, "D-Star".into(), None),
                ("HILL".into(), 146.94e6, "FM".into(), None),
                ("443.1000 MHz".into(), 443.1e6, "FM".into(), None)
            ]
        );
        assert_eq!(preview(text, HERE, &[]).expect("a table").left_out, 1);
    }

    #[test]
    fn reads_what_directories_write() {
        let short = "Output Freq,Input Freq,Offset,Uplink Tone,Downlink Tone,Call,Location,County,State,Modes,Digital Access\n\
            146.64000,146.04000,-,136.5,136.5,K1ABC,Smalltown,Some,Massachusetts,FM DMR,CC1\n\
            444.50000,449.50000,+,,,K1ABC,Smalltown,Some,Massachusetts,DMR,CC1\n";
        assert_eq!(
            list(short),
            [
                ("K1ABC Smalltown".into(), 146.64e6, "FM".into(), None),
                ("K1ABC Smalltown".into(), 444.5e6, "DMR".into(), None)
            ]
        );
        let long = "\"Callsign\",\"Nearest City\",\"Frequency\",\"Lat\",\"Long\",\"FM Analog\",\"DMR\",\"D-Star\"\n\
            \"K1XYZ\",\"Far \"\"off\"\"\",\"147.000\",\"40.5\",\"-71.0\",\"No\",\"No\",\"Yes\"\n\
            \"K1ABC\",\"Near\",\"146.700\",\"42.6\",\"-71.0\",\"Yes\",\"Yes\",\"No\"\n\
            \"K1OFF\",\"Off\",\"146.800\",\"42.6\",\"-71.0\",\"No\",\"No\",\"No\"\n";
        assert_eq!(
            list(long),
            [
                ("K1ABC Near".into(), 146.7e6, "FM".into(), Some(11)),
                ("K1XYZ Far \"off\"".into(), 147e6, "D-Star".into(), Some(222))
            ]
        );
        let all = preview(long, None, &[]).expect("a table");
        assert!(all.needs_grid && all.found.iter().all(|l| l.km.is_none()));
    }

    #[test]
    fn reads_the_ways_of_other_countries() {
        let text = "\u{feff}Exported today\n\nRufzeichen;Name;Freq;Locator;Mode\nx;DB0XX;439,0750;JO62;C4FM\nx;DB0YY;145.6125;JO62qm;FM\n";
        let found = preview(text, Place::of_grid("JO62"), &[]).expect("a table").found;
        assert_eq!((found[0].name.as_str(), found[0].freq_hz), ("DB0XX", 439.075e6));
        assert_eq!((found[0].mode.as_str(), found[0].km), ("Fusion", Some(0)));
        for (heading, value) in [
            ("Frequency (kHz)", "145600"),
            ("freq", "145600"),
            ("freq", "145600000"),
            ("RX", "145.6 MHz"),
            ("freq", "145,600,000"),
        ] {
            let found = list(&format!("name\t{heading}\na\t{value}\n"));
            assert_eq!(found[0].1, 145.6e6, "{heading} {value}");
        }
    }

    #[test]
    fn what_is_there_already_is_not_added_twice() {
        let text = "Name,Frequency\nA,146.94\nA,146.94\nB,147\n";
        let have =
            [Bookmark { name: "B".into(), freq_hz: 147e6, mode: "FM".into(), km: None, folder: None, note: None }];
        let p = preview(text, None, &have).expect("a table");
        assert_eq!((p.found.len(), p.known, p.needs_grid), (1, 2, false));
        let full = vec![have[0].clone(); bookmarks::MOST];
        let p = preview(text, None, &full).expect("a table");
        assert_eq!((p.found.len(), p.too_many), (0, 1));
    }

    #[test]
    fn what_fits_does_not_tell_where_in_its_square_the_station_is() {
        let mut text = String::from("Name,Frequency,Lat,Long\n");
        for n in 0..40 {
            text += &format!(
                "R{n},{},{},{}\n",
                145.0 + f64::from(n) / 100.0,
                52.0 + f64::from(n % 7) / 6.0,
                12.0 + f64::from(n) / 20.0
            );
        }
        let other =
            Bookmark { name: "B".into(), freq_hz: 147e6, mode: "FM".into(), km: None, folder: None, note: None };
        let have = vec![other; bookmarks::MOST - 9];
        let from = |grid| {
            let p = preview(&text, Place::of_grid(grid), &have).expect("a table");
            assert_eq!((p.found.len(), p.too_many), (9, 31));
            assert!(p.found.is_sorted_by_key(|b| b.km), "the nearest first, for the owner");
            let mut names: Vec<String> = p.found.into_iter().map(|b| b.name).collect();
            names.sort();
            names
        };
        assert_eq!(from("JO62aa"), from("JO62xx"));
        assert_ne!(from("JO62aa"), from("JO52aa"));
    }

    #[test]
    fn many_quotes_after_many_blanks_take_no_longer() {
        let started = std::time::Instant::now();
        let text = format!("Name,Frequency\n{}{},146.9\n", " ".repeat(2_000_000), "\" \" ".repeat(400_000));
        assert_eq!(preview(&text, HERE, &[]).expect("a table").found[0].name, "146.9000 MHz");
        // One second is plenty. Looking through the blanks at each quote took many minutes.
        assert!(started.elapsed() < std::time::Duration::from_secs(20), "{:?}", started.elapsed());
        let long: Vec<_> = rows(&format!("{},b\n", "é".repeat(100_000)), ',').collect();
        assert!(long[0][0].len() <= LONGEST_CELL + 1 && long[0][1] == "b");
        assert_eq!(rows("  \"a,\"\"b\"\"\" c\"d\",e", ',').next(), Some(vec!["  a,\"b\" c\"d\"".into(), "e".into()]));
    }

    #[test]
    fn strange_files_are_refused_or_survived() {
        for text in ["", "\0\0\0", "{\"a\": 1}", "frequency", "a,b,c\n1,2,3", "\"", ",,,,"] {
            assert!(preview(text, HERE, &[]).is_err(), "{text:?}");
        }
        let odd = "Name,Frequency,Lat,Long\n\"<b>\u{1b}x\u{7}\",146.9,999,NaN\ny,-5,,\nz,NaN,,\nw,1e300,,\n\"open,147.1,1,1\n";
        let p = preview(odd, HERE, &[]).expect("a table");
        assert_eq!((p.found.len(), p.left_out), (1, 4));
        assert_eq!((p.found[0].name.as_str(), p.found[0].km), ("<b> x", None));
        let long = format!("Name,Frequency\n{},146.9\n{}", "é".repeat(5000), "x,1\n".repeat(MOST_ROWS));
        assert!(preview(&long, HERE, &[]).is_err());
        let wide = format!("Name,Frequency\na,146.9{}\n", ",".repeat(100_000));
        assert_eq!(preview(&wide, HERE, &[]).expect("a table").found.len(), 1);
    }
}
