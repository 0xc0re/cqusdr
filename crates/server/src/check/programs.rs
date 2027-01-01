//! The programs of others that decoders need, and the server that writes captions.

use super::{Line, joined};
use crate::{finding, radios::Radios, updates};
use cq_decoders::NamedSpeech;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    net::SocketAddr,
    path::Path,
    thread,
    time::Duration,
};

const VOICE: &str = "digital-voice";
/// These say their version and end. What others make of a word they don't know is anybody's guess.
const VERSIONS: [(&str, &str); 3] = [("rtl_433", "-V"), ("dumphfdl", "--version"), ("dumpvdl2", "--version")];
const VERSION_WITHIN: Duration = Duration::from_secs(2);
const LONGEST_VERSION: usize = 60;

/// What a decoder program has to do here.
#[derive(Debug, Default)]
struct Work {
    names: Vec<String>,
    /// Those of them that are always to run, and where.
    always: BTreeSet<String>,
    ids: Vec<&'static str>,
}

/// How to add it, as docs/install.md has it.
fn how_to_add(program: &str, ready_made: bool) -> String {
    match program {
        "satellite-pictures" => "`tools/satellites.sh FOLDER` fetches it, into a folder of the PATH".into(),
        _ if ready_made => {
            format!("The ready-made image doesn't have it. To build one that does, `{}`", updates::BUILD_ALL)
        }
        "jt9" | "wsprd" => "On Debian and Ubuntu: `sudo apt install --no-install-recommends wsjtx`".into(),
        "rtl_433" => "On Debian and Ubuntu: `sudo apt install --no-install-recommends rtl-433`".into(),
        _ => "`tools/programs.sh FOLDER` puts it into a folder of the PATH. docs/decoders.md says how".into(),
    }
}

pub fn decoders(radios: Option<&Radios>) -> Vec<Line> {
    let mut always: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for band in radios.iter().flat_map(|r| r.on()).flat_map(|d| &d.bands) {
        for (id, _) in &band.background {
            always.entry(id).or_default().insert(&band.name);
        }
    }
    let (mut own, mut programs) = (0, BTreeMap::<String, Work>::new());
    for info in cq_decoders::registry() {
        let Some(program) = cq_decoders::program_of(info.id) else {
            own += usize::from(info.id != "captions");
            continue;
        };
        let work = programs.entry(program).or_default();
        work.names.push(info.name.into());
        work.ids.push(info.id);
        work.always.extend(always.get(info.id).into_iter().flatten().map(|band| format!("{} on {band}", info.name)));
    }
    let mut lines = vec![Line::ok("Decoders", format!("{own} are part of cqusdr and need no program"))];
    let versions = versions();
    lines.extend(programs.iter().map(|(program, work)| judged(program, work, versions.get(program.as_str()))));
    lines
}

fn judged(program: &str, work: &Work, version: Option<&String>) -> Line {
    let (what, names) = (format!("Program {program}"), joined(&work.names));
    if work.ids.first().is_some_and(|id| cq_decoders::unavailable(id).is_some()) {
        let mut why = format!("It isn't in the PATH, so these can't be read: {names}");
        if !work.always.is_empty() {
            let always: Vec<String> = work.always.iter().cloned().collect();
            why += &format!(". Switched on all the same: {}", joined(&always));
        }
        return Line::missing(&what, why).todo(how_to_add(program, updates::ready_made()));
    }
    if work.ids.iter().any(|id| cq_decoders::fails(id)) {
        return Line::wrong(&what, format!("It is there and failed three times in a row, for {names}"))
            .todo("The server's log says why");
    }
    let version = version.map(|v| format!(" and says it is {v}")).unwrap_or_default();
    Line::ok(&what, format!("It is there{version}, for {names}"))
}

/// Of those that are here, side by side because each may take a moment.
fn versions() -> BTreeMap<&'static str, String> {
    thread::scope(|all| {
        let asked: Vec<_> = VERSIONS.map(|(program, word)| (program, all.spawn(move || version(program, word)))).into();
        asked.into_iter().filter_map(|(program, said)| Some((program, said.join().ok()??))).collect()
    })
}

fn version(program: &str, word: &str) -> Option<String> {
    let path = cq_decoders::host::find_program(Path::new(program)).ok()?;
    let said = finding::listing(&path, &[word], VERSION_WITHIN).ok()?;
    version_in(&said, program)
}

/// Only the line that has it. An older one may answer with how it is used.
fn version_in(said: &str, program: &str) -> Option<String> {
    let line = said.lines().find(|l| l.contains(program) && l.contains(|c: char| c.is_ascii_digit()))?;
    let line = &line[line.find(program)?..];
    // rtl_433 goes on with what it can read from.
    let line = line.split(" inputs ").next().unwrap_or(line);
    Some(line.chars().take(LONGEST_VERSION).collect::<String>().trim().into())
}

fn kind(id: &str) -> &str {
    match id {
        "dmr" => "DMR",
        "dstar" => "D-Star",
        "ysf" => "Fusion",
        "nxdn" => "NXDN",
        "p25" => "P25",
        "m17" => "M17",
        "freedv" => "FreeDV",
        "rade" => "RADE",
        "nora" => "NORA V2",
        "nora1" => "NORA V1",
        "mondrian" => "Mondrian",
        "tetra" => "TETRA",
        "drm" => "DRM",
        "dab" => "DAB",
        "hd1" | "hd2" | "hd3" | "hd4" => "HD Radio",
        other => other,
    }
}

/// `missing` finds out which kinds can't be heard, and only matters if there is the program.
pub fn voice(missing: impl FnOnce() -> Result<Vec<&'static str>, String>) -> Vec<Line> {
    let what = format!("Program {VOICE}");
    if cq_decoders::voice::unavailable().is_some() {
        let why = "It isn't in the PATH, so there is no digital voice and no digital broadcast";
        return vec![Line::missing(&what, why).todo(how_to_add(VOICE, updates::ready_made()))];
    }
    let missing = match missing() {
        Ok(missing) => missing,
        Err(e) => {
            return vec![
                Line::wrong(&what, format!("It is there, but doesn't tell which voices it can play: {e}"))
                    .todo("Take the one that belongs to this version, from the folder programs"),
            ];
        }
    };
    let there = Line::ok(&what, "It is there, for digital voice and digital broadcasts");
    if missing.is_empty() {
        return vec![there];
    }
    let mut kinds: Vec<String> = missing.into_iter().map(|id| kind(id).to_owned()).collect();
    kinds.dedup();
    let without = Line::missing(
        "Digital voice",
        format!("The programs or the voice codec for these aren't there: {}", joined(&kinds)),
    )
    .todo("docs/install.md says under More modes how to add them");
    vec![there, without]
}

/// Nothing where nobody set them up. `named` is what the command line has, which counts before
/// `address` from the settings. One that never answered may only be offered, as by `compose.yml`.
pub fn captions(named: Option<NamedSpeech>, address: Option<SocketAddr>, has_answered: bool) -> Option<Line> {
    let (at, answer): (String, io::Result<()>) = match (named, address) {
        (Some(named), _) => (named.to_string(), cq_decoders::try_named_speech_server(named)),
        (None, Some(address)) => (address.to_string(), cq_decoders::try_speech_server(address)),
        (None, None) => return None,
    };
    const WHAT: &str = "Captions";
    const START: &str =
        "`scripts/speech.sh start`, or with Docker Compose `docker compose --profile captions up --detach`";
    Some(match answer {
        Ok(()) => Line::ok(WHAT, format!("The speech recognition at {at} takes connections")),
        Err(e) if has_answered => Line::wrong(WHAT, format!("The speech recognition at {at} doesn't answer: {e}"))
            .todo(format!("Start it: {START}")),
        Err(e) => Line::missing(WHAT, format!("No speech recognition has answered at {at} yet: {e}"))
            .todo(format!("If you want captions: {START}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_only_that() {
        let said = "\nrtl_433 version 25.02 (2025-02-19) inputs file rtl_tcp RTL-SDR SoapySDR\n";
        assert_eq!(version_in(said, "rtl_433").as_deref(), Some("rtl_433 version 25.02 (2025-02-19)"));
        assert_eq!(version_in("dumphfdl 1.7.0 (libacars 2.2.1)", "dumphfdl").map(|v| v.len()), Some(31));
    }
    use crate::check::State;
    use std::net::TcpListener;

    #[test]
    fn every_program_is_named_once_with_what_it_reads() {
        let lines = decoders(None);
        assert!(lines[0].state == State::Ok && lines[0].what == "Decoders");
        let mut names: Vec<_> = lines.iter().map(|l| l.what.clone()).collect();
        assert!(names.contains(&"Program jt9".into()) && names.contains(&"Program rtl_433".into()), "{names:?}");
        let all = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), all);
        assert!(lines.iter().all(|l| l.state != State::Wrong), "a program that isn't there is no mistake");
    }

    #[test]
    fn in_the_ready_made_image_it_says_how_to_build_the_other() {
        for program in ["dumphfdl", "jt9", VOICE] {
            assert!(how_to_add(program, true).contains(updates::BUILD_ALL), "{program}");
            assert!(!how_to_add(program, false).contains("CQ_IMAGE"), "{program}");
        }
        // No image has this one.
        assert!(how_to_add("satellite-pictures", true).contains("tools/satellites.sh"));
    }

    #[test]
    fn a_program_that_is_missing_says_what_was_switched_on() {
        // An id that no decoder has can't be used either.
        let work = Work { names: vec!["A".into(), "B".into()], always: ["A on 40 m".into()].into(), ids: vec!["?"] };
        let line = judged("rtl_433", &work, None);
        assert_eq!(line.state, State::Missing);
        assert!(line.why.contains("A and B") && line.why.contains("Switched on all the same: A on 40 m"), "{line}");
        assert!(line.todo.is_some_and(|t| t.contains("rtl-433")));
        let there = Work { ids: vec!["rtty"], names: vec!["RTTY".into()], ..Work::default() };
        let line = judged("x", &there, Some(&"x 1.2".into()));
        assert!(line.state == State::Ok && line.why.contains("x 1.2"), "{line}");
    }

    #[test]
    fn captions_only_have_a_line_once_they_are_set_up() {
        assert_eq!(captions(None, None, true), None);
        let there = TcpListener::bind("127.0.0.1:0").expect("a port");
        let at = there.local_addr().expect("bound");
        let state = |named: bool, has_answered| {
            let named = named.then(|| at.to_string().parse().expect("private"));
            captions(named, Some(at), has_answered).expect("a line").state
        };
        assert_eq!([state(false, true), state(true, true)], [State::Ok; 2]);
        drop(there);
        assert_eq!(
            [state(false, true), state(true, true), state(true, false)],
            [State::Wrong, State::Wrong, State::Missing]
        );
    }
}
