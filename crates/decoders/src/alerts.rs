//! Emergency alerts as weather radio and broadcasters in the United States send
//! them (SAME): a short burst of tones, three times over, before the voice.

use crate::clock::Clock;
use cq_proto::{At, Decoded, Decoder, DecoderInfo, Payload, Samples};
use num_complex::Complex32;
use std::f32::consts::TAU;

/// Samples per second.
pub const RATE: u32 = 12_000;
const BITS: f32 = 520.833;
const ONE_HZ: f32 = 2083.333;
const ZERO_HZ: f32 = 1562.5;
const BIT: usize = 23;
/// The byte that comes sixteen times before every burst.
const PREAMBLE: u8 = 0xAB;
const LONGEST: usize = 268;
/// The three copies come within this time.
const COPIES_S: u64 = 30;

/// Follows one tone over the length of a bit.
struct Tone {
    turn: Complex32,
    now: Complex32,
    line: [Complex32; BIT],
    sum: Complex32,
}

impl Tone {
    fn new(hz: f32) -> Self {
        let zero = Complex32::default();
        let turn = Complex32::from_polar(1.0, -TAU * hz / RATE as f32);
        Self { turn, now: Complex32::new(1.0, 0.0), line: [zero; BIT], sum: zero }
    }

    fn hear(&mut self, x: f32, n: usize) -> f32 {
        self.now *= self.turn;
        if n == 0 {
            // Rounding would add up over the hours.
            self.now /= self.now.norm();
            self.sum = self.line.iter().sum();
        }
        let new = self.now * x;
        self.sum += new - std::mem::replace(&mut self.line[n], new);
        self.sum.norm_sqr()
    }
}

pub struct Alerts {
    info: &'static DecoderInfo,
    freq_hz: f64,
    clock: Clock,
    one: Tone,
    zero: Tone,
    n: usize,
    /// Position within the bit, 0 to 1, and the last sample's sign.
    phase: f32,
    last: bool,
    bits: u16,
    /// Bits since the last whole byte, once the burst has begun.
    count: Option<u8>,
    text: String,
    told: Option<(String, u64)>,
}

impl Alerts {
    pub fn new(info: &'static DecoderInfo, freq_hz: f64, raw_rate: Option<u32>) -> Self {
        Self {
            info,
            freq_hz,
            clock: Clock::new(RATE, raw_rate),
            one: Tone::new(ONE_HZ),
            zero: Tone::new(ZERO_HZ),
            n: 0,
            phase: 0.0,
            last: false,
            bits: 0,
            count: None,
            text: String::new(),
            told: None,
        }
    }

    /// Returns a complete burst.
    fn hear(&mut self, x: f32) -> Option<String> {
        let bit = self.one.hear(x, self.n) > self.zero.hear(x, self.n);
        self.n = (self.n + 1) % BIT;
        self.phase += BITS / RATE as f32;
        if bit != self.last {
            // The tones change over in the middle between two decisions.
            self.last = bit;
            let off = if self.phase > 0.5 { self.phase - 1.0 } else { self.phase };
            self.phase -= off * 0.12;
        }
        // Decide half a bit after the change.
        let due = self.phase >= 0.5 && self.phase - BITS / RATE as f32 <= 0.5 - 1e-6;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        if due { self.bit(bit) } else { None }
    }

    fn bit(&mut self, bit: bool) -> Option<String> {
        self.bits = self.bits >> 1 | u16::from(bit) << 15;
        let Some(count) = &mut self.count else {
            if self.bits == u16::from_le_bytes([PREAMBLE; 2]) {
                self.count = Some(0);
                self.text.clear();
            }
            return None;
        };
        *count += 1;
        if *count < 8 {
            return None;
        }
        *count = 0;
        let byte = (self.bits >> 8) as u8;
        if byte == PREAMBLE && self.text.is_empty() {
            return None;
        }
        if (b' '..=b'~').contains(&byte) && self.text.len() < LONGEST {
            self.text.push(byte.into());
            // The last dash ends it; there are always the same number after the plus sign.
            let done = self.text.split_once('+').is_some_and(|(_, after)| after.matches('-').count() == 3);
            if !done {
                return None;
            }
            self.count = None;
            return Some(std::mem::take(&mut self.text));
        }
        self.count = None;
        None
    }
}

impl Decoder for Alerts {
    fn info(&self) -> &DecoderInfo {
        self.info
    }

    fn push(&mut self, samples: Samples<'_>, at: At, out: &mut Vec<Decoded>) {
        let Samples::Audio(audio) = samples else { return };
        if !self.clock.advance(at, audio.len()) {
            self.count = None;
        }
        for x in audio {
            let Some(burst) = self.hear(*x) else { continue };
            let now = self.clock.count();
            let copy = self
                .told
                .as_ref()
                .is_some_and(|(b, when)| *b == burst && now.saturating_sub(*when) < COPIES_S * u64::from(RATE));
            let Some(text) = read(&burst).filter(|_| !copy) else { continue };
            self.told = Some((burst, now));
            out.push(Decoded {
                decoder: self.info.id.into(),
                at,
                freq_hz: self.freq_hz,
                snr_db: None,
                drift: None,
                topic: self.info.topic,
                payload: Payload::Message { text, from: None, to: None, position: None },
            });
        }
    }

    fn reset(&mut self) {
        *self = Self { clock: self.clock.clone(), ..Self::new(self.info, self.freq_hz, None) };
        self.clock.reset();
    }
}

/// `ZCZC-WXR-TOR-048121-048113+0045-3581830-KFWD/NWS-`
fn read(burst: &str) -> Option<String> {
    let (head, tail) = burst.strip_prefix("ZCZC-")?.split_once('+')?;
    let mut parts = head.split('-');
    let (_from, event) = (parts.next()?, parts.next()?);
    let places: Vec<&str> = parts.filter(|p| p.len() == 6 && p.bytes().all(|b| b.is_ascii_digit())).collect();
    let mut tail = tail.split('-');
    let (lasts, _issued, station) = (tail.next()?, tail.next()?, tail.next()?);
    if event.len() != 3 || places.is_empty() || lasts.len() != 4 {
        return None;
    }
    let (hours, minutes): (u32, u32) = (lasts[..2].parse().ok()?, lasts[2..].parse().ok()?);
    let name = EVENTS.iter().find(|(code, _)| *code == event).map_or_else(|| format!("Alert {event}"), |e| e.1.into());
    let counties = if places.len() == 1 { "1 county".into() } else { format!("{} counties", places.len()) };
    // The first digit says which part of a county, the next two the state, 48 for Texas.
    Some(format!("{name}, {counties} ({}), for {}, from {}", places.join(" "), lasting(hours, minutes), station.trim()))
}

fn lasting(hours: u32, minutes: u32) -> String {
    match (hours, minutes) {
        (0, m) => format!("{m} minutes"),
        (1, 0) => "1 hour".into(),
        (h, 0) => format!("{h} hours"),
        (h, m) => format!("{h} h {m} min"),
    }
}

const EVENTS: [(&str, &str); 48] = [
    ("TOR", "Tornado warning"),
    ("TOA", "Tornado watch"),
    ("SVR", "Severe thunderstorm warning"),
    ("SVA", "Severe thunderstorm watch"),
    ("SVS", "Severe weather statement"),
    ("SPS", "Special weather statement"),
    ("FFW", "Flash flood warning"),
    ("FFA", "Flash flood watch"),
    ("FFS", "Flash flood statement"),
    ("FLW", "Flood warning"),
    ("FLA", "Flood watch"),
    ("FLS", "Flood statement"),
    ("HWW", "High wind warning"),
    ("HWA", "High wind watch"),
    ("EWW", "Extreme wind warning"),
    ("WSW", "Winter storm warning"),
    ("WSA", "Winter storm watch"),
    ("BZW", "Blizzard warning"),
    ("DSW", "Dust storm warning"),
    ("SQW", "Snow squall warning"),
    ("HUW", "Hurricane warning"),
    ("HUA", "Hurricane watch"),
    ("HLS", "Hurricane statement"),
    ("TRW", "Tropical storm warning"),
    ("TRA", "Tropical storm watch"),
    ("SSW", "Storm surge warning"),
    ("CFW", "Coastal flood warning"),
    ("SMW", "Special marine warning"),
    ("TSW", "Tsunami warning"),
    ("EQW", "Earthquake warning"),
    ("AVW", "Avalanche warning"),
    ("FRW", "Fire warning"),
    ("CEM", "Civil emergency message"),
    ("CDW", "Civil danger warning"),
    ("CAE", "Child abduction emergency"),
    ("LAE", "Local area emergency"),
    ("LEW", "Law enforcement warning"),
    ("HMW", "Hazardous materials warning"),
    ("NUW", "Nuclear power plant warning"),
    ("SPW", "Shelter in place warning"),
    ("EVI", "Evacuation immediate"),
    ("TOE", "Emergency telephone outage"),
    ("ADR", "Administrative message"),
    ("DMO", "Practice, not an alert"),
    ("RWT", "Weekly test, not an alert"),
    ("RMT", "Monthly test, not an alert"),
    ("NPT", "National test, not an alert"),
    ("EAN", "National emergency"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::Rng;

    fn send(text: &str, copies: usize, noise: f32) -> Vec<f32> {
        let mut audio = vec![0.0; 5000];
        let (mut phase, mut time) = (0.0_f32, 5000.0_f64);
        for _ in 0..copies {
            for byte in [PREAMBLE; 16].into_iter().chain(text.bytes()) {
                for i in 0..8 {
                    let hz = if byte >> i & 1 == 1 { ONE_HZ } else { ZERO_HZ };
                    time += f64::from(RATE) / f64::from(BITS);
                    while (audio.len() as f64) < time {
                        phase = (phase + hz / RATE as f32).fract();
                        audio.push((TAU * phase).sin() * 0.5);
                    }
                }
            }
            time += f64::from(RATE);
            audio.resize(time as usize, 0.0);
        }
        let mut rng = Rng(3);
        audio.iter_mut().for_each(|x| *x += rng.noise().re * noise);
        audio
    }

    fn hear(audio: &[f32]) -> Vec<String> {
        let mut decoder = crate::create("alerts", 162_400_000.0).expect("always there");
        let mut out = Vec::new();
        for (n, block) in audio.chunks(240).enumerate() {
            decoder.push(Samples::Audio(block), At { epoch: 1, sample: n as u64 * 5000 }, &mut out);
        }
        let text = |d: Decoded| if let Payload::Message { text, .. } = d.payload { text } else { String::new() };
        out.into_iter().map(text).collect()
    }

    #[test]
    fn a_warning_is_told_once() {
        let burst = "ZCZC-WXR-TOR-048121-048113+0045-3581830-KFWD/NWS-";
        let want = ["Tornado warning, 2 counties (048121 048113), for 45 minutes, from KFWD/NWS"];
        for noise in [0.0, 0.15, 0.3] {
            assert_eq!(hear(&send(burst, 3, noise)), want, "noise {noise}");
        }
    }

    #[test]
    fn noise_and_nonsense_warn_of_nothing() {
        let mut rng = Rng(9);
        let noise: Vec<f32> = (0..RATE * 120).map(|_| rng.noise().re).collect();
        assert!(hear(&noise).is_empty());
        for bad in
            ["ZCZC-", "ZCZC-WXR-TOR+0045-1-K-", "ZCZC-WXR-TOR-048121+9-1-K-", "hello", "ZCZC-WXR-TOR-048121+00é5-1-K-"]
        {
            assert_eq!(read(bad), None, "{bad}");
        }
        for (event, begins) in [("NPT", "National test, not an alert, 1"), ("SMW", "Special marine warning, 1")] {
            let burst = format!("ZCZC-PEP-{event}-000000+0030-3581830-KXYZ-");
            assert!(read(&burst).is_some_and(|t| t.starts_with(begins)), "{event}");
        }
        assert!(read("ZCZC-EAS-XYZ-048121+0130-3581830-KXYZ-").is_some_and(|t| t.starts_with("Alert XYZ, 1 county")));
    }
}
