//! One form per beacon to wsprnet.org, the way WSJT-X does it. The site has no
//! written rules for programs; what it takes is known from those that send there.

use super::{
    Spot,
    net::{self, Request},
    station::Station,
};
use crate::dates::Date;
use std::io;

pub const HOST: &str = "wsprnet.org";
/// Every slot begins on an even minute, and a beacon one second later.
const SLOT_MS: u64 = 120_000;
const START_MS: i64 = 1000;
/// Two-minute WSPR.
const MODE: u8 = 2;

pub fn form(station: &Station, spot: &Spot, dial_hz: f64, drift: f32) -> Option<String> {
    let sent = spot.at_ms as i64 - START_MS;
    let slot = (sent.max(0) as u64 + SLOT_MS / 2) / SLOT_MS * SLOT_MS;
    let dt = (sent - slot as i64) as f64 / 1000.0;
    let (date, time) = date_and_time(slot / 1000);
    let mhz = |hz: f64| format!("{:.6}", hz / 1e6);
    let fields = [
        ("function", "wspr".to_owned()),
        ("rcall", station.call.clone()),
        ("rgrid", station.grid.clone()),
        ("rqrg", mhz(dial_hz + 1500.0)),
        ("date", date),
        ("time", time),
        ("sig", spot.snr_db.to_string()),
        ("dt", format!("{dt:.1}")),
        ("drift", format!("{drift:.0}")),
        ("tqrg", mhz(spot.freq_hz)),
        ("tcall", spot.call.clone()),
        ("tgrid", spot.grid.clone().unwrap_or_default()),
        ("dbm", spot.power_dbm?.to_string()),
        ("version", concat!("cq", env!("CARGO_PKG_VERSION")).to_owned()),
        ("mode", MODE.to_string()),
    ];
    let encoded: Vec<String> = fields.iter().map(|(name, value)| format!("{name}={}", escape(value))).collect();
    Some(encoded.join("&"))
}

fn escape(s: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-._".contains(&b);
    s.bytes().map(|b| if plain(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

/// `yymmdd` and `hhmm`, in UTC, of seconds since 1970.
fn date_and_time(s: u64) -> (String, String) {
    let d = Date::of(s * 1000);
    (format!("{:02}{:02}{:02}", d.year % 100, d.month, d.day), format!("{:02}{:02}", d.hour, d.minute))
}

/// Sends a form and says whether the site took it.
pub fn post(host: &str, port: u16, form: &str) -> io::Result<bool> {
    let request = Request { method: "POST", path: "/post/", kind: "application/x-www-form-urlencoded", more: "" };
    let (status, answer) = net::ask(host, port, &request, form.as_bytes())?;
    if status != 200 {
        return Err(io::Error::other(format!("it answered {status}")));
    }
    Ok(answer.contains("spot(s) added") && !answer.contains(" 0 spot(s) added"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };

    #[test]
    fn a_form_with_everything_in_its_units() {
        let station = Station {
            call: "K1ABC".into(),
            grid: "FN42".into(),
            pskreporter: false,
            wsprnet: true,
            ..Station::default()
        };
        let spot = Spot {
            call: "PJ4/W9XYZ".into(),
            grid: Some("EN37".into()),
            freq_hz: 7_040_123.4,
            snr_db: -21,
            mode: "WSPR",
            // 24 December 2026, 19:58:00.4
            at_ms: 1_798_142_280_000 + 400,
            power_dbm: Some(37),
        };
        assert_eq!(
            form(&station, &spot, 7_038_600.0, -1.0).expect("complete"),
            "function=wspr&rcall=K1ABC&rgrid=FN42&rqrg=7.040100&date=261224&time=1958&sig=-21&dt=-0.6&drift=-1\
             &tqrg=7.040123&tcall=PJ4%2FW9XYZ&tgrid=EN37&dbm=37&version=cqVERSION&mode=2"
                .replace("VERSION", env!("CARGO_PKG_VERSION"))
        );
        assert!(form(&station, &Spot { power_dbm: None, ..spot }, 7e6, 0.0).is_none());
    }

    #[test]
    fn dates() {
        for (s, date) in [(0, "700101"), (951_782_400, "000229"), (1_709_251_199, "240229"), (1_798_761_600, "270101")]
        {
            assert_eq!(date_and_time(s).0, date);
        }
    }

    #[test]
    fn understands_the_answers() {
        for (reply, want) in [
            ("HTTP/1.1 200 OK\r\n\r\n1 spot(s) added", Some(true)),
            ("HTTP/1.1 200 OK\r\n\r\nsorry", Some(false)),
            ("HTTP/1.1 500 Oh\r\n\r\n", None),
        ] {
            let there = TcpListener::bind("127.0.0.1:0").expect("a port");
            let port = there.local_addr().expect("address").port();
            let server = std::thread::spawn(move || {
                let (mut s, _) = there.accept().expect("connects");
                let mut got = vec![0; 2000];
                let n = s.read(&mut got).expect("reads");
                s.write_all(reply.as_bytes()).expect("answers");
                String::from_utf8_lossy(&got[..n]).into_owned()
            });
            assert_eq!(post("127.0.0.1", port, "a=b").ok(), want);
            assert!(server.join().expect("ends").contains("Content-Length: 3\r\n"));
        }
    }
}
