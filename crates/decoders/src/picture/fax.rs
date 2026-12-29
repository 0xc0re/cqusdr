//! Weather fax: two lines a second, each half a second of brightness. A tone
//! starts it, thin white pulses show where lines begin, and another tone ends it.

use super::{Engine, Line, brightness, mean, to_byte};
use crate::RATE;
use std::f32::consts::TAU;

const LINE: usize = RATE as usize / 2;
/// About the finest the pitch can change at this sample rate.
const WIDTH: usize = 1200;
/// Brightness swings this often per second at the start and at the end.
const START_HZ: f32 = 300.0;
const STOP_HZ: f32 = 450.0;
/// Lines watched for the pulses that show where lines begin.
const PHASING: usize = 16;
/// Lines that have to look like a fax before one is drawn without its start.
const SURE: usize = 4;
/// The pulse takes this part of a line.
const PULSE: usize = LINE / 20;
/// The most lines in one picture; long before that someone missed the end.
const LONGEST: usize = 3000;
/// Places in a line at which it is compared with the one before.
const PLACES: usize = 60;
/// Lines that are looked back on, a minute of them, and how many have to look like a
/// fax for the picture to go on.
const LATELY: u32 = 120;
const ENOUGH: u32 = LATELY / 4;

#[derive(Default)]
pub struct Fax {
    pitch: Vec<f32>,
    /// Position of the first sample in `pitch`.
    first: usize,
    pictures: u32,
    state: State,
    /// The last line, coarsely.
    before: Vec<f32>,
    /// Which of the last lines looked like a fax, the newest in the lowest place.
    good: u128,
}

enum State {
    /// Between pictures, or tuned in when one had begun already.
    /// Counts the lines that looked like one.
    Unknown(usize),
    Starting,
    Phasing(Vec<f32>, usize),
    /// Picture number and next line.
    Drawing(u32, usize),
    /// After the end, waiting for the next start.
    Over,
}

impl Default for State {
    fn default() -> Self {
        State::Unknown(0)
    }
}

impl Engine for Fax {
    fn feed(&mut self, pitch: &[f32], out: &mut Vec<Line>) {
        self.pitch.extend_from_slice(pitch);
        // Finding where lines begin can use up almost two of them at once.
        while self.pitch.len() >= 2 * LINE {
            let used = self.line(out);
            self.pitch.drain(..used);
            self.first += used;
        }
    }

    fn reset(&mut self) {
        *self = Self { pictures: self.pictures, ..Self::default() };
    }
}

impl Fax {
    /// Deals with one line and says how far to move on.
    fn line(&mut self, out: &mut Vec<Line>) -> usize {
        let light: Vec<f32> = self.pitch[..LINE].iter().map(|hz| brightness(*hz)).collect();
        if swing(&light, START_HZ) {
            self.state = State::Starting;
            return LINE;
        }
        if swing(&light, STOP_HZ) {
            self.state = State::Over;
            return LINE;
        }
        // Noise has any pitch; a fax stays between black and white.
        let inside = light.iter().filter(|x| (-0.15..=1.15).contains(*x)).count();
        let clean = inside * 10 >= LINE * 8;
        // Something broad can stay there, too, but then no line is like the one before.
        let coarse: Vec<f32> = light.chunks(LINE / PLACES).map(|c| mean(c).clamp(0.0, 1.0)).collect();
        let good = clean && alike(&coarse, &self.before);
        self.before = coarse;
        self.good = self.good << 1 | u128::from(good);
        match &mut self.state {
            State::Over => {}
            State::Starting => self.state = State::Phasing(vec![0.0; LINE], 0),
            State::Phasing(sum, count) => {
                sum.iter_mut().zip(&light).for_each(|(s, x)| *s += x.clamp(0.0, 1.0));
                *count += 1;
                if *count == PHASING {
                    let begin = pulse(sum);
                    self.pictures += 1;
                    self.good = u128::MAX;
                    self.state = State::Drawing(self.pictures, 0);
                    // Begin with the next pulse.
                    return LINE + begin.unwrap_or(0);
                }
            }
            State::Unknown(seen) => {
                *seen = if good { *seen + 1 } else { 0 };
                if *seen == SURE {
                    self.pictures += 1;
                    self.good = u128::MAX;
                    self.state = State::Drawing(self.pictures, 0);
                }
            }
            State::Drawing(_, number) if *number >= LONGEST => self.state = State::Unknown(0),
            State::Drawing(..) if (self.good << (u128::BITS - LATELY)).count_ones() < ENOUGH => {
                self.state = State::Unknown(0);
            }
            State::Drawing(picture, number) => {
                if clean {
                    let gray = (0..WIDTH).map(|i| to_byte(mean(&light[i * LINE / WIDTH..(i + 1) * LINE / WIDTH])));
                    let rgb = gray.flat_map(|g| [g; 3]).collect();
                    let number = *number as u16;
                    out.push(Line { picture: *picture, number, width: WIDTH as u16, rgb, pos: self.first as f64 });
                }
                // A faded line stays empty, so that the rest keeps its shape.
                *number += 1;
            }
        }
        LINE
    }
}

/// Whether two lines could lie below each other in a chart: nearly the same, or light and
/// dark in the same places.
fn alike(a: &[f32], b: &[f32]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let apart = a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum::<f32>() / a.len() as f32;
    let (ma, mb) = (mean(a), mean(b));
    let sum = |f: &dyn Fn(f32, f32) -> f32| a.iter().zip(b).map(|(x, y)| f(x - ma, y - mb)).sum::<f32>();
    let (both, one, other) = (sum(&|x, y| x * y), sum(&|x, _| x * x), sum(&|_, y| y * y));
    apart < 0.05 || both > 0.6 * (one * other).sqrt()
}

/// Whether brightness swings between black and white this many times a second.
fn swing(light: &[f32], hz: f32) -> bool {
    let middle = mean(light);
    let (mut re, mut im, mut power) = (0.0, 0.0, 0.0);
    for (n, x) in light.iter().enumerate() {
        let x = (x - middle).clamp(-1.0, 1.0);
        let (s, c) = (TAU * hz * n as f32 / RATE as f32).sin_cos();
        re += x * c;
        im += x * s;
        power += x * x;
    }
    let n = light.len() as f32;
    // All of the power in one swing gives a half.
    power / n > 0.05 && (re * re + im * im) / n / power > 0.3
}

/// Where the pulse is that differs from the rest of the line, if there is one.
fn pulse(sum: &[f32]) -> Option<usize> {
    let all = mean(sum);
    let doubled: Vec<f32> = sum.iter().chain(&sum[..PULSE]).copied().collect();
    let at = |i: usize| (mean(&doubled[i..i + PULSE]) - all).abs();
    let best = (0..sum.len()).step_by(PULSE / 20).max_by(|a, b| at(*a).total_cmp(&at(*b)))?;
    // The pulse stands half before and half after the edge of the paper.
    (at(best) > 0.4 * PHASING as f32).then_some((best + PULSE / 2) % sum.len())
}

#[cfg(test)]
mod tests {
    use super::super::testkit::{Tones, difference, receive};
    use super::*;

    fn swings(t: &mut Tones, hz: f64, seconds: f64) {
        for n in 0..(seconds * hz * 2.0) as usize {
            t.shade((n % 2) as f32, 500.0 / hz);
        }
    }

    fn chart(x: f32, y: usize) -> f32 {
        if ((x * 10.0) as usize + y / 10).is_multiple_of(3) { 0.0 } else { 1.0 }
    }

    fn wanted(y: usize) -> Vec<u8> {
        (0..WIDTH).flat_map(|i| [to_byte(chart((i as f32 + 0.5) / WIDTH as f32, y)); 3]).collect()
    }

    fn draw(t: &mut Tones, lines: usize) {
        for y in 0..lines {
            (0..600).for_each(|i| t.shade(chart((i as f32 + 0.5) / 600.0, y), 500.0 / 600.0));
        }
    }

    #[test]
    fn a_chart_from_start_to_stop() {
        let mut t = Tones::default();
        t.hold(1900.0, 730.0);
        swings(&mut t, 300.0, 5.0);
        for _ in 0..40 {
            t.shade(1.0, 12.5);
            t.shade(0.0, 475.0);
            t.shade(1.0, 12.5);
        }
        draw(&mut t, 60);
        swings(&mut t, 450.0, 5.0);
        t.shade(0.0, 10_000.0);
        for snr_db in [40.0, 12.0] {
            let got = receive("fax", t.signal.clone(), snr_db);
            // Lines of the chart follow what is left of the pulses.
            let from = got.iter().position(|(.., rgb)| difference(rgb, &wanted(0)) < 60.0).expect("the chart");
            assert!((15..=30).contains(&from), "{from}");
            let miss: f32 = (0..55).map(|y| difference(&got[from + y].3, &wanted(y))).sum::<f32>() / 55.0;
            assert!(miss < if snr_db > 20.0 { 12.0 } else { 40.0 }, "{snr_db} dB: {miss}");
            assert!(got.iter().all(|(id, ..)| *id == got[0].0) && got.len() < from + 63, "{} {from}", got.len());
        }
    }

    #[test]
    fn lines_may_begin_anywhere() {
        for part in 0..20 {
            let mut fax = Fax { state: State::Starting, ..Fax::default() };
            let at = part * LINE / 20;
            let line: Vec<f32> =
                (0..LINE).map(|i| if (at..at + PULSE).contains(&i) { 2300.0 } else { 1500.0 }).collect();
            let mut out = Vec::new();
            for block in line.repeat(PHASING + 8).chunks(240) {
                fax.feed(block, &mut out);
            }
            assert!(out.len() >= 3, "{part}: {}", out.len());
            // The edge of the paper is in the middle of the pulse.
            let rgb = &out[1].rgb;
            assert!(rgb[0] > 200 && rgb[rgb.len() - 1] > 200 && rgb[rgb.len() / 2] < 50, "{part}");
        }
    }

    #[test]
    fn tuning_in_late_shows_the_rest_and_noise_shows_nothing() {
        let mut t = Tones::default();
        draw(&mut t, 20);
        assert!((13..=16).contains(&receive("fax", t.signal, 30.0).len()));
        let noise = crate::testkit::noise(30.0, &mut crate::testkit::Rng(5));
        assert_eq!(receive("fax", noise, 0.0).len(), 0);
    }

    /// Something far wider than a chart, such as a radar, fills all of what is heard and fades.
    fn broad(seconds: f32, delay_ms: f32, seed: u64) -> Vec<cq_proto::Iq> {
        let mut signal = crate::testkit::noise(seconds, &mut crate::testkit::Rng(seed));
        crate::testkit::fade(&mut signal, 0.2, delay_ms, &mut crate::testkit::Rng(seed + 100));
        signal.iter_mut().for_each(|z| *z *= 10.0);
        signal
    }

    #[test]
    fn a_broad_signal_that_fades_is_no_chart() {
        // With paths half a millisecond apart, only a part is left of what is heard, like tones.
        for (seed, delay_ms) in [(0, 0.5), (1, 0.6), (2, 0.6), (3, 1.0)] {
            let got = receive("fax", broad(300.0, delay_ms, seed), 25.0);
            assert_eq!(got.len(), 0, "seed {seed}, {delay_ms} ms");
        }
    }

    #[test]
    fn a_chart_that_goes_ends_and_the_next_is_another() {
        let mut t = Tones::default();
        draw(&mut t, 100);
        let first = t.signal.len();
        t.signal.extend(broad(120.0, 0.6, 9));
        let mut next = Tones::default();
        draw(&mut next, 100);
        t.signal.extend(next.signal);
        let got = receive("fax", t.signal, 25.0);
        let (one, two) = (got[0].0, got.last().expect("lines").0);
        assert_ne!(one, two, "{first}");
        assert!(got.iter().filter(|l| l.0 == two).count() >= 90);
        assert!(got.iter().all(|l| l.0 == one || l.0 == two));
    }
}
