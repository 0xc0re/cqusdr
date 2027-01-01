//! How each radio in use does: measured, or as the server that has it says.

use super::{
    Line, count, joined,
    place::{Answer, Server, Uses},
    reasons,
};
use crate::{
    args::{Args, Source},
    connect,
    hub::Hub,
    programs::{Program, Runs},
    radios::{Device, Radios},
};
use cq_proto::source::Stick;
use cq_radio::Measured;
use serde_json::Value;
use std::{
    thread,
    time::{Duration, Instant},
};

const MEASURED_FOR: Duration = Duration::from_secs(5);
/// Further off than this the time and the frequencies on the page are wrong, or samples get lost.
const MOST_OFF: f64 = 0.02;
/// More samples than this at full scale, and signals show up where there are none.
const MOST_FULL: f64 = 0.001;
/// A program that is started here gets this long until the first samples. SDRplay's takes some seconds.
const STARTS_WITHIN: Duration = Duration::from_secs(20);
const PAUSE: Duration = Duration::from_millis(300);
/// It ended this many times by itself, so it won't do better the next time.
const ENOUGH_STARTS: u32 = 2;

fn name(device: &Device) -> String {
    format!("Radio {}", device.name)
}

/// From the command line.
pub fn outside(args: &Args, radios: Option<&Radios>, server: &Server) -> Vec<Line> {
    // It has them, so what it says is all there is.
    if let Answer::Ours(_, health) = &server.answer {
        let all = health["radios"].as_array().map(Vec::as_slice).unwrap_or_default();
        // Strangers only hear "not working" from it. Why it doesn't is in the settings, if they are this folder's.
        let waits: Vec<_> = match radios.filter(|_| server.uses == Uses::Yes) {
            Some(radios) => connect::wanted(&args.source, radios),
            None => Vec::new(),
        };
        let waits = |id: &Value| waits.iter().any(|(d, way)| *id == d.id && way.is_err());
        let line = |radio: &Value| match radio["trouble"] {
            Value::String(_) if waits(&radio["id"]) => not_set_up(&named(radio, radios)),
            _ => told(radio, radios, false),
        };
        return all.iter().map(line).collect();
    }
    let Some(radios) = radios else {
        return vec![Line::skipped("Radios", "The settings, which name them, can't be read")];
    };
    let why = match (server.uses, &server.answer) {
        (Uses::Yes, _) => "The server that uses this data folder has it, and doesn't answer at the address above",
        (Uses::NoLocks, Answer::HangsUp | Answer::Other(_)) => {
            "A server may have it. The data folder has no locks to tell by, and what answers at the address above doesn't say"
        }
        (Uses::Unknown, _) => "A server may have it. This user isn't allowed to look whether one uses the data folder",
        _ => return measure(&args.source, radios),
    };
    let todo = match server.uses {
        Uses::Yes => "Give the --listen that the server was started with, or stop it to have the radio measured",
        Uses::NoLocks => "Stop the server to have the radio measured",
        _ => "Look as the user who runs the server",
    };
    if matches!(args.source, Source::Files(_)) {
        return vec![recording()];
    }
    radios.on().map(|device| Line::skipped(&name(device), why).todo(todo)).collect()
}

/// From the server itself, which knows more than it tells strangers.
pub fn inside(hub: &Hub) -> Vec<Line> {
    let all = hub.tuners();
    all.iter()
        .map(|tuner| {
            let radios = Radios { radios: vec![tuner.device()] };
            told(&serde_json::to_value(tuner.report()).unwrap_or_default(), Some(&radios), true)
        })
        .collect()
}

fn device<'a>(radio: &Value, radios: Option<&'a Radios>) -> Option<&'a Device> {
    radios.and_then(|r| r.radios.iter().find(|d| radio["id"] == d.id))
}

fn named(radio: &Value, radios: Option<&Radios>) -> String {
    device(radio, radios).map_or_else(|| format!("Radio {}", radio["id"].as_str().unwrap_or_default()), name)
}

fn not_set_up(what: &str) -> Line {
    Line::missing(what, "Not set up yet")
        .todo("Open the page, sign in as the owner, and add yours with “Find radios” under “Radios and bands”")
}

/// What `/healthz` has about one radio. `inside` is for its owner.
fn told(radio: &Value, radios: Option<&Radios>, inside: bool) -> Line {
    let (device, what) = (device(radio, radios), named(radio, radios));
    let not_read = "Not measured, because the server has it. It says:";
    if let Some(trouble) = radio["trouble"].as_str() {
        if trouble == connect::NOT_SET_UP {
            return not_set_up(&what);
        }
        let line = Line::wrong(&what, format!("{not_read} {trouble}"));
        return line.todo(if inside {
            "Look at it under Settings, Radios and bands"
        } else {
            "It tells the reason only to its owner: on the page under Settings, Overview, Check this station"
        });
    }
    let band = radio["band"].as_str();
    let band = band.map(|id| device.and_then(|d| d.band(id)).map_or(id, |b| &b.name));
    let number = |key: &str| count(radio[key].as_u64().unwrap_or_default());
    let mut why = format!("{not_read} it works");
    if let Some(band) = band {
        why += &format!(" on {band}");
    }
    why += &format!(
        ", set to {} samples a second, and {} were left out since it began because the computer was too slow",
        number("rate"),
        number("skipped_samples")
    );
    Line::skipped(&what, why)
}

fn recording() -> Line {
    Line::skipped("Radios", "With --file the station plays recordings and uses no radio")
}

/// All at the same time, as they have to work.
fn measure(source: &Source, radios: &Radios) -> Vec<Line> {
    if matches!(source, Source::Files(_)) {
        return vec![recording()];
    }
    let wanted = connect::wanted(source, radios);
    thread::scope(|all| {
        let looks: Vec<_> = wanted
            .iter()
            .map(|(device, way)| {
                all.spawn(move || match way {
                    Ok(way) => look(device, way),
                    // The only reason there is.
                    Err(_) => not_set_up(&name(device)),
                })
            })
            .collect();
        let crashed = || Line::wrong("Radio", "Looking at it crashed, which is a mistake in cqusdr");
        looks.into_iter().map(|look| look.join().unwrap_or_else(|_| crashed())).collect()
    })
}

fn look(device: &Device, way: &str) -> Line {
    let what = name(device);
    let here = match &device.runs {
        Some(Runs::Here { program, .. }) => Some(*program),
        _ => None,
    };
    if let Some(program) = here.filter(|p| !p.is_installed()) {
        let todo = match program {
            Program::RtlTcp => "On Debian and Ubuntu: `sudo apt install rtl-sdr`",
            Program::RtlConnector => {
                "It is part of OpenWebRX and not in Debian. Or choose another under Settings, Radios and bands, Its program"
            }
            Program::SoapyConnector => {
                "docs/install.md says under Other radios how to build it. Or choose another under Settings, Radios and bands, \
                 Its program"
            }
        };
        return Line::wrong(&what, format!("Its program {} is not in the PATH", program.name())).todo(todo);
    }
    match read(device, way) {
        Ok(measured) => judged(&what, device, &measured),
        Err(why) => Line::wrong(&what, why).todo(match here {
            Some(_) => "See whether the radio is plugged in, and whether another program uses it",
            None => "See whether its program runs there, has its radio, and lets this computer in",
        }),
    }
}

fn read(device: &Device, way: &str) -> Result<Measured, String> {
    let (mut source, keeper) = connect::reach(device, way).map_err(|e| reasons(&e))?;
    let until = Instant::now() + STARTS_WITHIN;
    loop {
        let why = match source.measure(MEASURED_FOR) {
            Ok(measured) => return Ok(measured),
            Err(why) => why,
        };
        let Some(keeper) = &keeper else { return Err(why) };
        let seen = keeper.seen();
        if Instant::now() >= until || seen.trouble.is_some() && seen.starts >= ENOUGH_STARTS {
            return Err(format!("{why}. {}", keeper.last_words()));
        }
        thread::sleep(PAUSE);
    }
}

fn judged(what: &str, device: &Device, measured: &Measured) -> Line {
    let Some(band) = device.bands.first() else { return Line::missing(what, "It has no bands") };
    let set = f64::from(band.rate);
    let (off, full) = (measured.rate() / set - 1.0, measured.full_share());
    let why = format!(
        "{} samples a second came where {} are set ({:+.2} %), measured for {:.1} s on {}, its first band. \
         {:.2} % of them were at full scale",
        count(measured.rate().round() as u64),
        count(band.rate.into()),
        off * 100.0,
        measured.lasted.as_secs_f64(),
        band.name,
        full * 100.0
    );
    let (mut wrong, mut todo) = (Vec::new(), Vec::new());
    if off.abs() > MOST_OFF {
        wrong.push(format!("the rate is more than {:.0} % off", MOST_OFF * 100.0));
        todo.push(if off < 0.0 {
            "Choose a lower sample rate for that band, try another USB port, or see whether the computer or the \
             network is too busy."
        } else {
            "Choose another sample rate for that band: its program doesn't take this one."
        });
    }
    if full > MOST_FULL {
        wrong.push(format!("more than {:.1} % are at full scale, so strong signals are cut off", MOST_FULL * 100.0));
        todo.push(if Stick::place(device.stick, band.center_hz).direct {
            "Gain does nothing with direct sampling: put an attenuator or a filter before the stick."
        } else {
            "Lower the gain under Settings, Radios and bands, or keep the strongest station out with a filter."
        });
    }
    if wrong.is_empty() {
        return Line::ok(what, why);
    }
    Line::wrong(what, format!("{why}: {}", joined(&wrong))).todo(todo.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::State;
    use serde_json::json;

    fn measured(rate: f64, full: f64) -> Measured {
        let samples = (rate * 5.0) as u64;
        Measured { samples, full: (samples as f64 * full) as u64, lasted: Duration::from_secs(5) }
    }

    #[test]
    fn a_rate_or_a_gain_that_is_off_is_wrong() {
        let device = Radios::default().running().clone();
        let set = f64::from(device.bands[0].rate);
        let line = |rate: f64, full| judged("Radio a", &device, &measured(set * rate, full));
        for (rate, full) in [(1.0, 0.0), (0.985, 0.0009), (1.015, 0.0)] {
            assert_eq!(line(rate, full).state, State::Ok, "{rate} {full}");
        }
        let slow = line(0.9, 0.0);
        assert!(slow.state == State::Wrong && slow.why.contains("450,000 samples a second came where 500,000 are set"));
        assert!(slow.why.contains("(-10.00 %)") && !slow.why.contains("cut off"), "{slow}");
        let loud = line(1.0, 0.01);
        assert!(loud.state == State::Wrong && loud.why.contains("1.00 % of them were at full scale"), "{loud}");
        let both = line(1.1, 0.01).to_string();
        assert!(both.contains("2 % off and more than 0.1 %") && both.contains("Lower the gain"), "{both}");
    }

    #[test]
    fn with_direct_sampling_gain_is_no_advice() {
        let mut device = Radios::default().running().clone();
        device.stick = Some(Stick::Direct);
        let line = judged("Radio a", &device, &measured(device.bands[0].rate.into(), 0.01)).to_string();
        assert!(line.contains("attenuator") && !line.contains("Lower the gain"), "{line}");
    }

    #[test]
    fn without_locks_an_address_that_is_taken_keeps_the_radio() {
        let args = Args::parse(["--check".to_owned()]).expect("right").expect("to run");
        for answer in [Answer::HangsUp, Answer::Other("nothing".into())] {
            let lines = outside(&args, Some(&Radios::default()), &Server { uses: Uses::NoLocks, answer });
            assert!(lines.iter().all(|l| l.state == State::Skipped && l.why.contains("no locks")), "{lines:?}");
        }
    }

    #[test]
    fn the_example_of_a_new_station_is_missing_and_not_wrong() {
        let args = Args::parse(["--check".to_owned()]).expect("right").expect("to run");
        let radios = Radios::default();
        let health = json!({ "radios": [{ "id": radios.running().id, "trouble": "not working" }] });
        let look = |args: &Args, uses| {
            let server = Server { uses, answer: Answer::Ours(503, health.clone()) };
            outside(args, Some(&radios), &server).remove(0)
        };
        let line = look(&args, Uses::Yes);
        assert!(line.state == State::Missing && line.to_string().contains("Find radios"), "{line}");
        // Another folder's station, or one that was told where its radio is.
        assert_eq!(look(&args, Uses::No).state, State::Wrong);
        let given = Args::parse(["--check", "--radio", "rtl_tcp:stick:1"].map(String::from)).expect("right");
        assert_eq!(look(&given.expect("to run"), Uses::Yes).state, State::Wrong);
        let line = told(&json!({ "id": "radio", "trouble": connect::NOT_SET_UP }), Some(&radios), true);
        assert_eq!(line.state, State::Missing, "{line}");
    }

    #[test]
    fn what_the_server_says_stands_in_for_a_measurement() {
        let radios = Radios::default();
        let id = &radios.running().id;
        let works = json!({ "id": id, "trouble": null, "band": "80m", "rate": 500_000, "skipped_samples": 1234 });
        let line = told(&works, Some(&radios), false);
        assert_eq!(line.state, State::Skipped);
        assert!(line.why.contains("it works on 80 m, set to 500,000") && line.why.contains("1,234"), "{line}");
        // Bands that are only for the owner aren't named to strangers.
        let line = told(&json!({ "id": "x", "trouble": null, "rate": 1 }), Some(&radios), false);
        assert!(line.what == "Radio x" && !line.why.contains(" on "), "{line}");
        let line = told(&json!({ "id": id, "trouble": "not working" }), Some(&radios), false);
        assert!(line.state == State::Wrong && line.to_string().contains("Check this station"), "{line}");
    }
}
