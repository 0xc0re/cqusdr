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

#[derive(Default)]
pub struct Fax {
    pitch: Vec<f32>,
    /// Position of the first sample in `pitch`.
    first: usize,
    pictures: u32,
    state: State,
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
        match &mut self.state {
            State::Over => {}
            State::Starting => self.state = State::Phasing(vec![0.0; LINE], 0),
            State::Phasing(sum, count) => {
                sum.iter_mut().zip(&light).for_each(|(s, x)| *s += x.clamp(0.0, 1.0));
                *count += 1;
                if *count == PHASING {
                    let begin = pulse(sum);
                    self.pictures += 1;
                    self.state = State::Drawing(self.pictures, 0);
                    // Begin with the next pulse.
                    return LINE + begin.unwrap_or(0);
                }
            }
            State::Unknown(seen) => {
                *seen = if clean { *seen + 1 } else { 0 };
                if *seen == SURE {
                    self.pictures += 1;
                    self.state = State::Drawing(self.pictures, 0);
                }
            }
            State::Drawing(_, number) if *number >= LONGEST => self.state = State::Unknown(0),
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
}
