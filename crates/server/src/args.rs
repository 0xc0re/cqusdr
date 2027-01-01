//! The command line.

use crate::{programs::is_driver, radios::Kind};
use cq_decoders::NamedSpeech;
use std::{net::SocketAddr, path::PathBuf};

pub const HELP: &str = "\
Usage: cqusdr [--radio settings | --radio HOST:PORT[:CONTROL] | --file PATH] [options]
       cqusdr --import-openwebrx PATH [--data DIR]
       cqusdr --new-owner-key [--data DIR]
       cqusdr --new-person-key NAME [--data DIR]
       cqusdr (--backup FILE | --restore FILE) [--data DIR] [--overwrite]
       cqusdr --check [the same options as the server's]

  --file PATH                   play a recording, such as 80m-3750kHz-500k.cs16;
                                give it again for a second radio, and so on
  --radio HOST:PORT[:CONTROL]   connect to a running radio connector. Without CONTROL its
                                commands go to the next port
  --radio rtl_tcp:HOST:PORT     connect to a running rtl_tcp, for RTL-SDR sticks
  --radio settings              do what the settings page says for each radio: start its
                                program, or connect to one that runs. This is what it
                                does when you say nothing
  --first-radio DRIVER          on the very first start, begin with bands for this kind of
                                radio instead of an SDRplay: hackrf, airspy, airspyhf, lime,
                                plutosdr, rtlsdr or what else SoapySDR calls its driver
  --import-openwebrx PATH       add the bands of an OpenWebRX settings.json, while
                                the server is stopped; that file stays as it is
  --new-owner-key               make a new owner's key and show it; signs everyone out,
                                also while the server runs
  --new-person-key NAME         the same for someone you added by name
  --backup FILE                 write all settings and keys into one file that only you
                                can read; - is the standard output. The gallery is left out
  --restore FILE                take them back, while the server is stopped; - is the
                                standard input
  --overwrite                   let --backup replace a file, and --restore replace
                                settings; those are kept in a folder beside the new ones
  --check                       look whether everything the station needs is there, say it
                                in one line each, and end. It measures each radio for some
                                seconds, unless the server has it. Changes no settings. The
                                exit status is 1 if something is wrong
  --listen ADDRESS:PORT         where browsers connect (default 127.0.0.1:8095)
  --data DIR                    settings and the owner's key (default ./data)
  --history-gb N                most memory for going back in time (default 1.5,
                                from 0.01 to 1000)
  --speech HOST:PORT            the whisper.cpp server that writes captions, when it is not
                                on this computer, as with Docker. What is said on the air
                                is sent there, so it has to be your own and on a private
                                network. Counts instead of the one in the settings
  --debug                       say more in the log, such as what a KiwiSDR sends before
                                its first sound
  --version                     say which version this is, and what it was built from
  --help                        show this";

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// One for each radio.
    Files(Vec<PathBuf>),
    /// Only bring in the bands of another program's settings.
    Import(PathBuf),
    /// Only make a new key.
    NewOwnerKey,
    NewPersonKey(String),
    /// Only write the settings into this file, or take them out of it.
    Backup(PathBuf),
    Restore(PathBuf),
    Radio {
        host: String,
        port: u16,
        control: Option<u16>,
    },
    RtlTcp {
        host: String,
        port: u16,
    },
    /// Each radio in the settings says how to get at it.
    Settings,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Args {
    pub source: Source,
    pub listen: SocketAddr,
    pub data: PathBuf,
    pub history_gb: f64,
    /// Only from here and never from the page: sound is sent there.
    pub speech: Option<NamedSpeech>,
    /// A backup may replace a file, and settings that are brought back those that are there.
    pub overwrite: bool,
    /// Debug lines in the log.
    pub debug: bool,
    /// Only look whether a server with these options would have all it needs.
    pub check: bool,
    /// The driver of the radio a new station begins with.
    first: Option<String>,
}

impl Args {
    /// The kind of radio whose bands a new station begins with, when it isn't the usual one.
    pub fn first_radio(&self) -> Option<Kind> {
        match &self.source {
            Source::RtlTcp { .. } => Some(Kind::RtlSdr),
            Source::Radio { .. } | Source::Settings => self.first.as_deref().map(Kind::of_driver),
            _ => None,
        }
    }

    /// `None` means the person asked for help.
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Option<Self>, String> {
        let mut args = args.into_iter();
        let mut source = None;
        let mut listen = SocketAddr::from(([127, 0, 0, 1], 8095));
        let mut data = PathBuf::from("data");
        let mut first = None;
        let (mut history_gb, mut speech, mut overwrite, mut debug, mut check) = (1.5, None, false, false, false);
        while let Some(name) = args.next() {
            if name == "--help" || name == "-h" {
                return Ok(None);
            }
            let mut value = || args.next().ok_or(format!("{name} needs a value"));
            match name.as_str() {
                "--file" if matches!(source, Some(Source::Files(_))) => {
                    if let Some(Source::Files(files)) = &mut source {
                        files.push(value()?.into());
                    }
                }
                "--file" | "--radio" | "--import-openwebrx" | "--new-owner-key" | "--new-person-key" | "--backup"
                | "--restore"
                    if source.is_some() =>
                {
                    return Err("give one of --file, --radio, --import-openwebrx, --new-owner-key, --new-person-key, \
                                --backup and --restore"
                        .into());
                }
                "--backup" => source = Some(Source::Backup(value()?.into())),
                "--restore" => source = Some(Source::Restore(value()?.into())),
                "--overwrite" => overwrite = true,
                "--debug" => debug = true,
                "--check" => check = true,
                "--file" => source = Some(Source::Files(vec![value()?.into()])),
                "--import-openwebrx" => source = Some(Source::Import(value()?.into())),
                "--new-owner-key" => source = Some(Source::NewOwnerKey),
                "--new-person-key" => source = Some(Source::NewPersonKey(value()?)),
                "--radio" => {
                    let text = value()?;
                    source = Some(if text == "settings" { Source::Settings } else { radio(&text)? });
                }
                "--listen" => {
                    let v = value()?;
                    listen =
                        v.parse().map_err(|_| format!("{v} is not an address and port, such as 127.0.0.1:8095"))?;
                }
                "--first-radio" => {
                    let driver = value()?;
                    if !is_driver(&driver) {
                        return Err(format!("{driver} is not the name of a driver, such as hackrf"));
                    }
                    first = Some(driver);
                }
                "--data" => data = value()?.into(),
                "--speech" => speech = Some(value()?.parse()?),
                "--history-gb" => {
                    let v = value()?;
                    history_gb = v
                        .parse()
                        .ok()
                        .filter(|gb| (0.01..=1000.0).contains(gb))
                        .ok_or(format!("{v} is not a number of gigabytes between 0.01 and 1000"))?;
                }
                _ => return Err(format!("unknown option {name}")),
            }
        }
        let source = source.unwrap_or(Source::Settings);
        if overwrite && !matches!(source, Source::Backup(_) | Source::Restore(_)) {
            return Err("--overwrite goes with --backup or --restore".into());
        }
        if check
            && !matches!(source, Source::Files(_) | Source::Radio { .. } | Source::RtlTcp { .. } | Source::Settings)
        {
            return Err("--check goes with what the server runs with, not with other tasks".into());
        }
        Ok(Some(Self { source, listen, data, history_gb, speech, overwrite, debug, check, first }))
    }
}

/// Where a radio's program listens: `HOST:PORT[:CONTROL]` or `rtl_tcp:HOST:PORT`.
pub fn radio(text: &str) -> Result<Source, String> {
    if text == "settings" {
        return Ok(Source::Settings);
    }
    let wrong = || format!("{text} is not HOST:PORT or HOST:PORT:CONTROL");
    let port = |p: &str| p.parse::<u16>().ok().filter(|p| *p != 0).ok_or_else(wrong);
    if let Some(rest) = text.strip_prefix("rtl_tcp:") {
        let (host, main) = rest.rsplit_once(':').filter(|(host, _)| !host.is_empty()).ok_or_else(wrong)?;
        return Ok(Source::RtlTcp { host: host.into(), port: port(main)? });
    }
    let fields: Vec<&str> = text.split(':').collect();
    let (host, main, control) = match fields[..] {
        [host, main] => (host, main, None),
        [host, main, control] => (host, main, Some(port(control)?)),
        _ => return Err(wrong()),
    };
    if host.is_empty() {
        return Err(wrong());
    }
    Ok(Source::Radio { host: host.into(), port: port(main)?, control })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Option<Args>, String> {
        Args::parse(line.split_whitespace().map(String::from))
    }

    #[test]
    fn reads_every_option() {
        let a = parse("--radio localhost:4590:4591 --listen 0.0.0.0:80 --data /d --history-gb 2")
            .expect("ok")
            .expect("run");
        assert_eq!(a.source, Source::Radio { host: "localhost".into(), port: 4590, control: Some(4591) });
        assert_eq!((a.listen.port(), a.history_gb), (80, 2.0));
        let a = parse("--radio rtl_tcp:stick:1234").expect("ok").expect("run");
        assert_eq!(a.source, Source::RtlTcp { host: "stick".into(), port: 1234 });
        assert_eq!(parse("--radio settings").expect("ok").expect("run").source, Source::Settings);
        let a = parse("--listen 0.0.0.0:80 --data /d --restore - --overwrite").expect("ok").expect("run");
        assert_eq!((&a.source, a.overwrite), (&Source::Restore("-".into()), true));
        assert!(!a.debug && parse("--debug").expect("ok").expect("run").debug);
        let a = parse("--speech speech:8178").expect("ok").expect("run");
        assert_eq!(a.speech.map(|s| s.to_string()), Some("speech:8178".into()));
        assert_eq!(parse("--backup f").expect("ok").expect("run").source, Source::Backup("f".into()));
        assert_eq!(parse("").expect("ok").expect("run").source, Source::Settings);
        let a = parse("--file x.cs16").expect("ok").expect("run");
        assert_eq!(a.listen.to_string(), "127.0.0.1:8095");
        assert_eq!(a.source, Source::Files(vec!["x.cs16".into()]));
        let a = parse("--file x --data /d --file y").expect("ok").expect("run");
        assert_eq!(a.source, Source::Files(vec!["x".into(), "y".into()]));
        assert_eq!(parse("--radio settings").expect("ok").expect("run").source, Source::Settings);
    }

    #[test]
    fn new_keys_need_no_radio() {
        let a = parse("--new-owner-key --data /d").expect("ok").expect("run");
        assert_eq!((a.source, a.data), (Source::NewOwnerKey, "/d".into()));
        // As inside the container, whose entry point gives the other options.
        let a = parse("--listen 0.0.0.0:1 --data /d --new-person-key Ann").expect("ok").expect("run");
        assert_eq!(a.source, Source::NewPersonKey("Ann".into()));
    }

    #[test]
    fn a_check_takes_the_options_of_the_server() {
        let a = parse("--check --radio rtl_tcp:stick:1234 --listen 0.0.0.0:80 --data /d").expect("ok").expect("run");
        assert!(a.check && a.source == Source::RtlTcp { host: "stick".into(), port: 1234 });
        assert!(parse("--check").expect("ok").expect("run").check && !parse("").expect("ok").expect("run").check);
    }

    #[test]
    fn a_new_station_begins_with_the_radio_it_is_started_for() {
        let first = |line: &str| parse(line).expect("ok").expect("run").first_radio();
        assert_eq!(first("--radio radio:4590 --first-radio hackrf"), Some(Kind::HackRf));
        assert_eq!(first("--first-radio bladerf"), Some(Kind::Other));
        assert_eq!(first("--radio rtl_tcp:stick:1234"), Some(Kind::RtlSdr));
        assert_eq!(first("--radio radio:4590"), None);
    }

    #[test]
    fn refuses_nonsense() {
        for line in [
            "--new-person-key",
            "--new-owner-key --file a",
            "--new-owner-key --backup a",
            "--file",
            "--file a --radio b:1",
            "--file a --file b --radio b:1",
            "--radio a:1 --radio b:1",
            "--file a --file",
            "--radio b",
            "--radio :1",
            "--radio rtl_tcp:1234",
            "--radio rtl_tcp:a:b",
            "--file a --history-gb NaN",
            "--speech",
            "--speech speech",
            "--speech 203.0.113.9:8178",
            "--first-radio",
            "--first-radio a,b=c",
            "--x",
            "--backup",
            "--backup a --restore b",
            "--file a --backup b",
            "--file a --overwrite",
            "--check --backup a",
            "--new-owner-key --check",
            "--check --import-openwebrx a",
        ] {
            assert!(parse(line).is_err(), "{line}");
        }
        assert_eq!(parse("--help"), Ok(None));
    }
}
