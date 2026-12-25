//! Slow-scan television. A picture starts with a code that names its kind; from
//! then on every line is placed by time, corrected by the sync pulses.

use super::{Engine, Line, brightness, mean, to_byte};
use crate::RATE;

const PER_MS: f64 = RATE as f64 / 1000.0;
const SYNC_HZ: f32 = 1200.0;
const LEADER_HZ: f32 = 1900.0;
const LEADER_MS: f64 = 300.0;
const BIT_MS: f64 = 30.0;
/// Leader, start bit, seven bits and parity, stop bit.
const CODE_MS: f64 = LEADER_MS + 10.0 * BIT_MS;
/// A signal may be tuned this far off.
const OFF_HZ: f32 = 150.0;
/// How often to look for a new code, in samples.
const LOOK_EVERY: usize = 24;

/// Where the parts of a line are, in milliseconds from its start.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Colors {
    /// Starts of green, blue and red, and how long each lasts.
    Gbr {
        starts: [f64; 3],
        ms: f64,
    },
    /// Brightness of every line, and one of the two colors in turn.
    Robot36,
    Robot72,
    /// Two lines at once: brightness, two colors for both, brightness.
    Pd {
        ms: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Kind {
    code: u8,
    width: usize,
    height: usize,
    line_ms: f64,
    /// The sync pulse in each line, and how long it lasts.
    sync: (f64, f64),
    /// Between the code and the first line.
    before_ms: f64,
    colors: Colors,
}

const fn martin(code: u8, height: usize, ms: f64) -> Kind {
    let gap = 0.572;
    let starts = [4.862 + gap, 4.862 + 2.0 * gap + ms, 4.862 + 3.0 * gap + 2.0 * ms];
    let line_ms = 4.862 + 4.0 * gap + 3.0 * ms;
    Kind { code, width: 320, height, line_ms, sync: (0.0, 4.862), before_ms: 0.0, colors: Colors::Gbr { starts, ms } }
}

const fn scottie(code: u8, height: usize, ms: f64) -> Kind {
    let sync = 3.0 + 2.0 * ms;
    let starts = [1.5, 3.0 + ms, sync + 9.0 + 1.5];
    let line_ms = sync + 10.5 + ms;
    Kind { code, width: 320, height, line_ms, sync: (sync, 9.0), before_ms: 9.0, colors: Colors::Gbr { starts, ms } }
}

const fn pd(code: u8, width: usize, height: usize, ms: f64) -> Kind {
    let line_ms = 22.08 + 4.0 * ms;
    Kind { code, width, height, line_ms, sync: (0.0, 20.0), before_ms: 0.0, colors: Colors::Pd { ms } }
}

const fn robot(code: u8, line_ms: f64, colors: Colors) -> Kind {
    Kind { code, width: 320, height: 240, line_ms, sync: (0.0, 9.0), before_ms: 0.0, colors }
}

const KINDS: [Kind; 14] = [
    martin(44, 256, 146.432),
    martin(40, 256, 73.216),
    scottie(60, 256, 138.24),
    scottie(56, 256, 88.064),
    scottie(76, 256, 345.6),
    robot(8, 150.0, Colors::Robot36),
    robot(12, 300.0, Colors::Robot72),
    pd(93, 320, 256, 91.52),
    pd(99, 320, 256, 170.24),
    pd(95, 640, 496, 121.6),
    pd(98, 512, 400, 195.584),
    pd(96, 640, 496, 183.04),
    pd(97, 640, 496, 244.48),
    pd(94, 800, 616, 228.8),
];

#[derive(Default)]
pub struct Sstv {
    pitch: Vec<f32>,
    /// Position of the first sample in `pitch`.
    first: usize,
    looked: usize,
    pictures: u32,
    now: Option<Picture>,
}

struct Picture {
    id: u32,
    kind: Kind,
    /// Where the next line begins, in samples since the start.
    next: f64,
    line: usize,
    off_hz: f32,
    /// How much longer the sender's lines are than they should be.
    stretch: f64,
    /// Robot 36 sends each color with every other line.
    red: Vec<f32>,
    blue: Vec<f32>,
}

impl Engine for Sstv {
    fn feed(&mut self, pitch: &[f32], out: &mut Vec<Line>) {
        self.pitch.extend_from_slice(pitch);
        self.look();
        while let Some(picture) = &mut self.now {
            let end = picture.next + (picture.kind.line_ms + 15.0) * PER_MS;
            if end >= (self.first + self.pitch.len()) as f64 {
                break;
            }
            picture.read(&self.pitch, self.first, out);
            if picture.line >= picture.kind.height {
                self.now = None;
            }
        }
        // Keep what the next line or a code that is still arriving may need.
        let code = self.looked.saturating_sub(LOOK_EVERY);
        let needed = self.now.as_ref().map_or(code, |p| code.min((p.next - 10.0 * PER_MS).max(0.0) as usize));
        let done = needed.saturating_sub(self.first).min(self.pitch.len());
        // Moving everything along is only worth it now and then.
        if done > RATE as usize {
            self.pitch.drain(..done);
            self.first += done;
        }
    }

    fn reset(&mut self) {
        *self = Self { pictures: self.pictures, ..Self::default() };
    }
}

impl Sstv {
    fn look(&mut self) {
        let len = (CODE_MS * PER_MS) as usize;
        self.looked = self.looked.max(self.first);
        while self.looked + len + LOOK_EVERY <= self.first + self.pitch.len() {
            let from = self.looked - self.first;
            self.looked += LOOK_EVERY;
            let Some((code, off_hz)) = read_code(&self.pitch[from..from + len]) else { continue };
            // Found at the first place that will do; the best one is a little later.
            let best = (0..LOOK_EVERY * 3).step_by(3).filter(|d| from + d + len <= self.pitch.len());
            let best =
                best.map(|d| (edges(&self.pitch[from + d..from + d + len]), d)).max_by(|a, b| a.0.total_cmp(&b.0));
            let begin = self.first + from + best.map_or(0, |(_, d)| d) + len;
            self.looked = begin;
            let Some(kind) = KINDS.iter().find(|k| k.code == code) else { continue };
            self.pictures += 1;
            self.now = Some(Picture {
                id: self.pictures,
                kind: *kind,
                next: begin as f64 + kind.before_ms * PER_MS,
                line: 0,
                off_hz,
                stretch: 0.0,
                red: vec![0.5; kind.width],
                blue: vec![0.5; kind.width],
            });
        }
    }
}

fn bit(code: &[f32], n: usize) -> &[f32] {
    let from = LEADER_MS + n as f64 * BIT_MS;
    // The edges of a bit still ring from the one before.
    &code[((from + 4.0) * PER_MS) as usize..((from + BIT_MS - 4.0) * PER_MS) as usize]
}

/// The kind of picture and how far off it is tuned.
fn read_code(code: &[f32]) -> Option<(u8, f32)> {
    // The cheapest test first: this runs hundreds of times a second.
    let start = mean(bit(code, 0));
    if (start - SYNC_HZ).abs() > OFF_HZ + 60.0 {
        return None;
    }
    let leader = &code[(20.0 * PER_MS) as usize..((LEADER_MS - 10.0) * PER_MS) as usize];
    let off = mean(leader) - LEADER_HZ;
    let steady = leader.iter().filter(|hz| (*hz - LEADER_HZ - off).abs() < 120.0).count();
    let near = |hz: f32| (hz - off - SYNC_HZ).abs() < 60.0;
    if off.abs() > OFF_HZ || steady * 10 < leader.len() * 7 || !near(start) || !near(mean(bit(code, 9))) {
        return None;
    }
    let mut bits = 0;
    for n in 0..8 {
        let hz = mean(bit(code, n + 1)) - off;
        if !(1040.0..=1360.0).contains(&hz) {
            return None;
        }
        bits |= u8::from(hz < SYNC_HZ) << n;
    }
    (bits.count_ones() % 2 == 0).then_some((bits & 0x7F, off))
}

/// Largest when the start bit begins exactly where it should.
fn edges(code: &[f32]) -> f32 {
    let at = (LEADER_MS * PER_MS) as usize;
    let part = (8.0 * PER_MS) as usize;
    mean(&code[at - part..at]) - mean(&code[at..at + part])
}

impl Picture {
    fn read(&mut self, pitch: &[f32], first: usize, out: &mut Vec<Line>) {
        let kind = self.kind;
        self.follow_sync(pitch, first);
        let start = self.next;
        let scale = PER_MS * (1.0 + self.stretch);
        let scan = |from_ms: f64, ms: f64, n: usize| -> Vec<f32> {
            let at = |i: usize| (start - first as f64 + (from_ms + ms * i as f64 / n as f64) * scale).max(0.0);
            let part = |i: usize| {
                let (a, b) = (at(i) as usize, (at(i + 1).ceil() as usize).max(at(i) as usize + 1));
                brightness(mean(&pitch[a.min(pitch.len())..b.min(pitch.len())]) - self.off_hz)
            };
            (0..n).map(part).collect()
        };
        let width = kind.width;
        let mut lines = Vec::new();
        match kind.colors {
            Colors::Gbr { starts, ms } => {
                let [g, b, r] = starts.map(|from| scan(from, ms, width));
                lines.push((0..width).flat_map(|i| [r[i], g[i], b[i]].map(to_byte)).collect());
            }
            Colors::Robot36 => {
                let light = scan(12.0, 88.0, width);
                // The gap before the color tells which of the two it is.
                let blue = mean(&scan(100.5, 3.5, 4)) > 0.5;
                *(if blue { &mut self.blue } else { &mut self.red }) = scan(106.0, 44.0, width);
                lines.push(mix(&light, &self.red, &self.blue));
            }
            Colors::Robot72 => {
                let (light, red, blue) = (scan(12.0, 138.0, width), scan(156.0, 69.0, width), scan(231.0, 69.0, width));
                lines.push(mix(&light, &red, &blue));
            }
            Colors::Pd { ms } => {
                let [one, red, blue, two] = [0.0, 1.0, 2.0, 3.0].map(|n| scan(22.08 + n * ms, ms, width));
                lines.push(mix(&one, &red, &blue));
                lines.push(mix(&two, &red, &blue));
            }
        }
        for rgb in lines {
            out.push(Line { picture: self.id, number: self.line as u16, width: width as u16, rgb, pos: start });
            self.line += 1;
        }
        self.next += kind.line_ms * scale;
    }

    /// Move a little towards where the sync pulse really is, if it can be heard.
    fn follow_sync(&mut self, pitch: &[f32], first: usize) {
        let (from_ms, ms) = self.kind.sync;
        let expected = self.next - first as f64 + from_ms * PER_MS;
        let (reach, len) = ((4.0 * PER_MS) as i64, (ms * PER_MS) as usize);
        let pulse = |d: i64| {
            let a = usize::try_from(expected as i64 + d).ok()?;
            Some((mean(pitch.get(a..a + len)?) - self.off_hz - SYNC_HZ).abs())
        };
        let found = (-reach..=reach).filter_map(|d| Some((pulse(d)?, d))).min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, d)) = found.filter(|(miss, _)| *miss < 90.0) else { return };
        // Noise moves single pulses, so trust only the trend.
        self.next += d as f64 * 0.15;
        self.stretch = (self.stretch + d as f64 * 0.01 / (self.kind.line_ms * PER_MS)).clamp(-0.003, 0.003);
    }
}

/// Brightness and two color differences to red, green and blue, in the narrow
/// range of television.
fn mix(light: &[f32], red: &[f32], blue: &[f32]) -> Vec<u8> {
    let pixel = |i: usize| {
        let y = 1.164 * (light[i] - 0.063);
        let (r, b) = (red[i] - 0.502, blue[i] - 0.502);
        [y + 1.596 * r, y - 0.813 * r - 0.392 * b, y + 2.017 * b].map(to_byte)
    };
    (0..light.len()).flat_map(pixel).collect()
}

#[cfg(test)]
mod tests {
    use super::super::testkit::{Tones, difference, receive};
    use super::*;

    fn code(tones: &mut Tones, code: u8) {
        for (hz, ms) in [(1900.0, 300.0), (1200.0, 10.0), (1900.0, 300.0), (1200.0, 30.0)] {
            tones.hold(hz, ms);
        }
        let bits = code | (code.count_ones() as u8 % 2) << 7;
        for n in 0..8 {
            tones.hold(if bits >> n & 1 == 1 { 1100.0 } else { 1300.0 }, 30.0);
        }
        tones.hold(1200.0, 30.0);
    }

    /// Slanted bars in three colors.
    fn color(x: f64, y: usize) -> [f32; 3] {
        let bar = ((x * 8.0 + y as f64 / 16.0) as usize) % 4;
        [[0.9, 0.1, 0.1], [0.1, 0.9, 0.1], [0.1, 0.1, 0.9], [0.9, 0.9, 0.9]][bar]
    }

    fn wanted(width: usize, y: usize) -> Vec<u8> {
        (0..width).flat_map(|x| color((x as f64 + 0.5) / width as f64, y).map(to_byte)).collect()
    }

    fn send(kind: &Kind, lines: usize, stretch: f64) -> Tones {
        let mut t = Tones::default();
        t.hold(1000.0, 700.0);
        code(&mut t, kind.code);
        let s = 1.0 + stretch;
        t.hold(SYNC_HZ, kind.before_ms * s);
        let scan = |t: &mut Tones, y: usize, ms: f64, shade: &dyn Fn([f32; 3]) -> f32| {
            for x in 0..kind.width {
                t.shade(shade(color((x as f64 + 0.5) / kind.width as f64, y)), ms * s / kind.width as f64);
            }
        };
        let light = |[r, g, b]: [f32; 3]| 0.063 + 0.257 * r + 0.504 * g + 0.098 * b;
        let red = |[r, g, b]: [f32; 3]| 0.502 + 0.439 * r - 0.368 * g - 0.071 * b;
        let blue = |[r, g, b]: [f32; 3]| 0.502 - 0.148 * r - 0.291 * g + 0.439 * b;
        let mut y = 0;
        while y < lines {
            match kind.colors {
                Colors::Gbr { ms, .. } if kind.before_ms > 0.0 => {
                    for (part, sync) in [(1, false), (2, true), (0, false)] {
                        t.shade(0.0, 1.5 * s);
                        scan(&mut t, y, ms, &|c| c[part]);
                        if sync {
                            t.hold(SYNC_HZ, 9.0 * s);
                        }
                    }
                }
                Colors::Gbr { ms, .. } => {
                    t.hold(SYNC_HZ, 4.862 * s);
                    for part in [1, 2, 0] {
                        t.shade(0.0, 0.572 * s);
                        scan(&mut t, y, ms, &|c| c[part]);
                    }
                    t.shade(0.0, 0.572 * s);
                }
                Colors::Robot36 | Colors::Robot72 => {
                    let fast = kind.colors == Colors::Robot36;
                    t.hold(SYNC_HZ, 9.0 * s);
                    t.shade(0.0, 3.0 * s);
                    scan(&mut t, y, if fast { 88.0 } else { 138.0 }, &light);
                    for n in 0..2 {
                        if fast && n != y % 2 {
                            continue;
                        }
                        t.shade(n as f32, 4.5 * s);
                        t.hold(1900.0, 1.5 * s);
                        scan(&mut t, y, if fast { 44.0 } else { 69.0 }, if n == 0 { &red } else { &blue });
                    }
                }
                Colors::Pd { ms } => {
                    t.hold(SYNC_HZ, 20.0 * s);
                    t.shade(0.0, 2.08 * s);
                    scan(&mut t, y, ms, &light);
                    scan(&mut t, y, ms, &red);
                    scan(&mut t, y, ms, &blue);
                    scan(&mut t, y + 1, ms, &light);
                    y += 1;
                }
            }
            y += 1;
        }
        t.hold(1000.0, 900.0);
        t
    }

    fn compare(kind: &Kind, stretch: f64, snr_db: f32) -> f32 {
        let lines = 24;
        let got = receive("sstv", send(kind, lines, stretch).signal, snr_db);
        assert!(got.len() >= lines, "{}: {} lines", kind.code, got.len());
        let miss = got.iter().take(lines).map(|(id, width, y, rgb)| {
            assert_eq!((*id, usize::from(*width)), (1, kind.width));
            difference(rgb, &wanted(kind.width, usize::from(*y)))
        });
        miss.sum::<f32>() / lines as f32
    }

    #[test]
    fn every_kind_of_picture() {
        for kind in &KINDS {
            // Where two colors share a line, bars between the colors differ a little.
            let miss = compare(kind, 0.0, 40.0);
            assert!(miss < 26.0, "{}: off by {miss}", kind.code);
        }
    }

    #[test]
    fn a_clock_that_is_off_and_noise_do_not_tear_the_picture() {
        let straight = compare(&KINDS[0], 0.0, 40.0);
        for (stretch, snr_db, more) in [(0.0004, 40.0, 6.0), (-0.0004, 40.0, 6.0), (0.0, 15.0, 25.0)] {
            let miss = compare(&KINDS[0], stretch, snr_db);
            assert!(miss < straight + more, "{stretch} {snr_db}: {miss} against {straight}");
        }
    }

    #[test]
    fn noise_and_voices_start_nothing() {
        let mut rng = crate::testkit::Rng(3);
        let noise = crate::testkit::noise(60.0, &mut rng);
        assert_eq!(receive("sstv", noise, 0.0).len(), 0);
    }
}
