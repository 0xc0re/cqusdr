use super::*;

const TUNING: Tuning = Tuning { freq_hz: 7_200_000.0, mode: Mode::Lsb, low_hz: -2800.0, high_hz: -100.0 };

fn range(low_hz: f64, high_hz: f64) -> Range {
    Range { low_hz, high_hz, name: "40 m".into() }
}

#[test]
fn only_voices_can_be_heard_from_elsewhere() {
    for mode in [Mode::Usb, Mode::Lsb, Mode::Am, Mode::Sam] {
        let spec = RxSpec::new(7_200_000.0, mode);
        let tuning = Tuning::of(&spec).expect("a voice");
        assert_eq!((tuning.mode, tuning.low_hz, tuning.high_hz), (mode, spec.low_hz, spec.high_hz));
        assert!(Tuning::of(&RxSpec { freq_hz: f64::NAN, ..spec }).is_none());
    }
    for mode in [Mode::Cw, Mode::Fm, Mode::Wfm, Mode::Dmr, Mode::FreeDv, Mode::Drm] {
        assert!(Tuning::of(&RxSpec::new(7_200_000.0, mode)).is_none(), "{mode:?}");
    }
}

#[test]
fn the_whole_passband_has_to_fit() {
    assert!(range(7_000_000.0, 7_200_000.0).has(&TUNING), "nothing of LSB lies above its carrier");
    assert!(!range(7_198_000.0, 7_300_000.0).has(&TUNING));
    assert!(!range(7_200_000.0, 8_000_000.0).has(&TUNING));
    assert!(!range(f64::NAN, f64::NAN).has(&TUNING));
}

#[test]
fn every_end_says_what_happened_with_its_numbers() {
    let full = |said: &str| Refusal::Backoff(said.into());
    let refusals = [
        (full(""), "All listener slots taken."),
        (full("Too many users"), "All listener slots taken. Site says: “Too many users”."),
        (Refusal::TooMany, "Too many requests (HTTP 429)."),
        (Refusal::Shut(403), "Refused (HTTP 403)."),
        (Refusal::HungUp, "Closed by the site before any sound."),
        (Refusal::Redirect(302), "Redirect (HTTP 302) not followed."),
        (Refusal::Redirect(0), "Redirect not followed."),
        (Refusal::Unreachable(Fail::NoName), "DNS lookup failed, no address for this name."),
        (Refusal::Unreachable(Fail::NameTimedOut), "No DNS answer within 10 s."),
        (Refusal::Unreachable(Fail::Refused), "TCP connection refused on that port."),
        (Refusal::Unreachable(Fail::TimedOut), "No TCP answer within 10 s."),
        (Refusal::Unreachable(Fail::Mute), "Connected, but no HTTP answer within 10 s."),
        (Refusal::Unreachable(Fail::Http(502)), "Site is down behind its proxy (HTTP 502)."),
        (Refusal::Stranger, "Not an OpenWebRX server."),
        (Refusal::Unplayable, "Unknown audio compression, can't be played."),
        (Refusal::InUse, "This station is connected there already, for another receiver. One connection per site."),
    ];
    for (refusal, words) in &refusals {
        assert_eq!(refusal.why(Kind::OpenWebRx), *words);
    }
    assert_eq!(Refusal::Stranger.why(Kind::KiwiSdr), "Not a KiwiSDR server.");
    assert!(refusals[..15].iter().all(|(r, _)| r.rest() >= BETWEEN));
    let long = full(&"x".repeat(80)).why(Kind::OpenWebRx);
    assert!(long.ends_with("x…”.") && long.chars().count() < 90, "{long}");

    let band = |low: f64, high: f64| End::OtherBand(Range { low_hz: low, high_hz: high, name: "20 m".into() });
    let ends = [
        (End::Lost, "Connection lost again after one reconnect."),
        (
            band(14_000_000.0, 14_350_000.0),
            "Now on 14.000 to 14.350 MHz (20 m), so 7.185 MHz isn't covered. Disconnected.",
        ),
        (
            band(7_184_000.0, 7_300_000.0),
            "Now on 7.184 to 7.300 MHz (20 m), so 7.185 MHz isn't fully covered. Disconnected.",
        ),
        (End::TimeUp(Limit::Site(Duration::from_secs(600))), "Session limit of the site reached (10 min)."),
        (End::TimeUp(Limit::Ours(Duration::from_secs(4 * 3600))), "Our limit for one session reached (4 h)."),
        (End::TimeUp(Limit::Sent("Bye".into())), "Session ended by the site. Site says: “Bye”."),
        (End::HungUp, "Connection closed by the site."),
        (End::Silent(Duration::from_secs(10)), "No sound for 10 s, disconnected."),
        (End::Nonsense, "Unreadable or too much data, disconnected."),
        (
            End::Unasked("compressed"),
            "Site sends compressed sound although we asked for uncompressed mono, disconnected.",
        ),
        (End::DayUsed, "Daily listening limit of the site reached for this station's address."),
        (End::NoPlace, "Listener slot withdrawn by the site: none left for other programs."),
        (End::Never, "Address is on this station's list “Never use” now, disconnected."),
    ];
    for (end, words) in &ends {
        assert_eq!((end.why(7_185_000.0).as_str(), end.may_retry()), (*words, *end == End::Lost));
    }
}

#[test]
fn what_the_map_brings_has_its_own_words_states_and_rests() {
    use PlaceState::{Busy, Gone, Refused};
    let certificate = |flaw, words| (Refusal::Certificate(flaw), Refused, 120, words);
    for (refusal, state, rest, words) in [
        (
            Refusal::Password,
            Refused,
            12 * 3600,
            "Password required, or only channels with a password are free. We never send one.",
        ),
        (Refusal::Code("badp=6".into()), Refused, 180, "Refused by the site (badp=6)."),
        (
            Refusal::NoRate(Duration::from_secs(10)),
            Refused,
            180,
            "No sound: the site did not send audio_rate within 10 s, disconnected.",
        ),
        (Refusal::Quiet(Duration::from_secs(10)), Refused, 180, "No message for 10 s before any sound, disconnected."),
        (Refusal::NoApps, Refused, 12 * 3600, "Refused: the site lets no other programs in."),
        (Refusal::DayUsed, Refused, 24 * 3600, "Daily listening limit of the site reached for this station's address."),
        (
            Refusal::SameAddress,
            Busy,
            180,
            "One listener per address, and somebody at this station's is connected already.",
        ),
        (Refusal::Off(String::new()), Gone, 180, "Receiver is switched off."),
        (Refusal::Off("Storm".into()), Gone, 180, "Receiver is switched off. Site says: “Storm”."),
        certificate(Flaw::Expired, "TLS certificate has expired, not connected."),
        certificate(Flaw::NotYetValid, "TLS certificate is not valid yet, not connected."),
        certificate(Flaw::OtherName, "TLS certificate is for another name, not connected."),
        certificate(Flaw::UnknownIssuer, "TLS certificate is from an unknown issuer, not connected."),
        certificate(Flaw::Other, "TLS certificate is invalid, not connected."),
        // Nobody was asked, so nobody has a rest.
        (Refusal::Never, Refused, 0, "Address is on this station's list “Never use”, not connected."),
        (Refusal::StationFull, Refused, 0, "All 4 connections of this station to other receivers are in use."),
    ] {
        let said = refusal.why(Kind::KiwiSdr);
        assert_eq!((said.as_str(), refusal.state(), refusal.rest().as_secs()), (words, state, rest));
    }
    assert_eq!((End::DayUsed.state(), End::DayUsed.rest().as_secs()), (Gone, 24 * 3600));
    assert_eq!((End::NoPlace.state(), End::NoPlace.rest().as_secs()), (Busy, 180));
    assert_eq!((End::Never.state(), End::Never.rest()), (Refused, BETWEEN));
    assert!(registry::LONGEST_REST >= End::DayUsed.rest());
}

#[test]
fn words_of_another_site_are_short_and_harmless() {
    assert_eq!(clean("  40 m\r\n\tvoice \u{202e}\0"), "40 m voice");
    assert_eq!(clean(&"x".repeat(1_000_000)).len(), LONGEST_WORDS);
    assert_eq!(clean("\u{202e}\u{200b}"), "");
}

#[test]
fn only_a_station_that_can_connect_offers_it() {
    let dir = tempfile::tempdir().expect("a folder");
    assert!(!Elsewhere::open(dir.path(), None, None).expect("opens").is_there());
    let whole = Elsewhere::open(dir.path(), Some(Arc::new(stand_in::Places::default())), None).expect("opens");
    assert!(whole.is_there() && whole.kept().list.places.is_empty());
}

#[test]
fn whoever_was_shown_the_door_stays_away_for_a_while() {
    let range = range(3_500_000.0, 4_000_000.0);
    let rests = [
        End::Lost,
        End::OtherBand(range),
        End::TimeUp(Limit::Site(BETWEEN)),
        End::HungUp,
        End::Silent(BETWEEN),
        End::Nonsense,
    ]
    .map(|end| end.rest());
    assert_eq!(rests.map(|r| r.as_secs()), [120, 120, 180, 180, 180, 180]);
}

#[test]
fn no_mark_that_nobody_sees_is_left() {
    for mark in ['\u{ad}', '\u{61c}', '\u{180e}', '\u{200e}', '\u{202e}', '\u{2067}', '\u{206f}', '\u{e0041}'] {
        assert_eq!(clean(&format!("a{mark}b")), "ab", "U+{:04X}", mark as u32);
    }
}
