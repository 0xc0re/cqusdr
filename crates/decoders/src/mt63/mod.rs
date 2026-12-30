//! MT63: 64 carriers side by side, each reversing its phase or not for every bit.
//!
//! A character is one of 64 Walsh functions, upright or inverted, with one bit
//! on each carrier. The bits are also spread in time, over 32 characters or 64.
//! Every other carrier is half a character later than its neighbors. Nothing
//! marks where a character begins and the tuning may be off by several carriers,
//! so everything is tried, and what fits the Walsh functions best wins.
//!
//! Written from the description by Pawel Jalocha SP9VRC; how the bits are
//! spread in time was measured on signals.

use crate::{
    held::{Row, Taker},
    text::{Char, Engine},
};
use cq_proto::Iq;
use rustfft::{Fft, FftPlanner};
use std::{collections::VecDeque, f32::consts::PI, sync::Arc};

const CARRIERS: usize = 64;
/// In samples, whatever the width: from one character to the next, what is
/// looked at for one, and the distance between two looks.
const STEP: usize = 200;
const LONG: usize = 328;
const LOOK: usize = 25;
const LOOKS: usize = STEP / LOOK;
const FFT: usize = 512;
/// Lines of the spectrum from one carrier to the next.
const FINE: usize = 4;
/// How far the tuning may be off, in hertz.
const REACH_HZ: f32 = 40.0;
/// How much of what was received so far counts with each new character.
const KEPT: f32 = 0.9;
/// How well the best of the functions fits to noise on average, 1 being perfect.
const NOISE: f32 = 0.42;
/// How much better it must fit to a signal.
const OPEN: f32 = 0.13;

/// By how many characters each carrier is later than the first one, for both ways to spread.
const LATER: [[u8; CARRIERS]; 2] = [later(false), later(true)];

const fn later(long: bool) -> [u8; CARRIERS] {
    let mut all = [0; CARRIERS];
    let (mut carrier, mut at, len) = (1, 0, if long { 64 } else { 32 });
    while carrier < CARRIERS {
        let step = match carrier {
            _ if !long => 4 + (carrier - 1) % 4,
            // Not in order, but this is how it is sent.
            31 => 32,
            32 => 31,
            _ => carrier,
        };
        at = (at + len - step % len) % len;
        all[carrier] = at as u8;
        carrier += 1;
    }
    all
}

struct Fit {
    sure: f32,
    code: u8,
    /// How much of the power is where that character has it.
    share: f32,
}

pub struct Mt63 {
    width_hz: f32,
    /// Whole carriers of mistuning to try, either way.
    reach: usize,
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    signal: VecDeque<Iq>,
    gone: u64,
    count: usize,
    /// The spectrum at each look: for each line between two carriers, all carriers.
    looks: VecDeque<Vec<Iq>>,
    /// For each beginning and line, how alike the phases of one character are.
    alike: Vec<Iq>,
    /// Which of these is read now.
    now: (usize, usize),
    /// For both ways to spread, one for each whole carrier of mistuning.
    rows: Vec<Row>,
    taker: Taker,
    snr: f32,
}

impl Mt63 {
    pub fn new(width_hz: f32) -> Self {
        let reach = (REACH_HZ / (width_hz / CARRIERS as f32)) as usize;
        let window = (0..LONG).map(|n| 0.5 - 0.5 * (2.0 * PI * (n as f32 + 0.5) / LONG as f32).cos()).collect();
        Self {
            width_hz,
            reach,
            fft: FftPlanner::new().plan_fft_forward(FFT),
            window,
            signal: VecDeque::new(),
            gone: 0,
            count: 0,
            // Enough for the bits of one character, the one before each, mistuning, and reading a row again.
            looks: VecDeque::from(vec![
                vec![Iq::default(); FINE * (CARRIERS + 2 * reach)];
                (CARRIERS + 3 + Row::LEN) * LOOKS
            ]),
            alike: vec![Iq::default(); LOOKS * FINE],
            now: (0, 0),
            rows: vec![Row::new(); 2 * (2 * reach + 1)],
            taker: Taker::default(),
            snr: 0.1,
        }
    }

    pub fn rate(width_hz: f32) -> f32 {
        width_hz / CARRIERS as f32 * (FFT / FINE) as f32
    }

    pub fn cutoff_hz(width_hz: f32) -> f32 {
        width_hz / 2.0 + REACH_HZ + width_hz / 50.0
    }

    /// Carriers looked at, with those only reached when the tuning is off.
    fn wide(&self) -> usize {
        CARRIERS + 2 * self.reach
    }

    /// Lines from the middle, for a line between two carriers and a carrier.
    fn line(&self, fine: usize, carrier: usize) -> i32 {
        (carrier as i32 - (CARRIERS / 2 + self.reach) as i32) * FINE as i32 + fine as i32 - 1
    }

    /// By how much the phase of a carrier changed in the character before the look `back`.
    fn turn(&self, back: usize, fine: usize, carrier: usize) -> Iq {
        let last = self.looks.len() - 1 - back;
        let n = fine * self.wide() + carrier;
        let turned = -2.0 * PI * (self.line(fine, carrier) * STEP as i32).rem_euclid(FFT as i32) as f32 / FFT as f32;
        self.looks[last][n] * self.looks[last - LOOKS][n].conj() * Iq::from_polar(1.0, turned)
    }

    fn look(&mut self, out: &mut Vec<Char>) {
        let mut all: Vec<Iq> = self.signal.iter().zip(&self.window).map(|(z, w)| z * w).collect();
        all.resize(FFT, Iq::default());
        self.fft.process(&mut all);
        let lines = (0..FINE).flat_map(|fine| (0..self.wide()).map(move |carrier| (fine, carrier)));
        let heard =
            lines.map(|(fine, carrier)| all[self.line(fine, carrier).rem_euclid(FFT as i32) as usize]).collect();
        self.looks.push_back(heard);
        let begins = self.count % LOOKS;
        self.count += 1;
        self.looks.pop_front();
        for fine in 0..FINE {
            let turns: Vec<Iq> =
                (0..self.wide()).map(|c| self.turn(if c % 2 == 1 { 0 } else { LOOKS / 2 }, fine, c)).collect();
            let most = middle(&turns);
            // Not in proportion to the power: between two characters there is less of it.
            let sum: Iq = turns
                .iter()
                .map(|turn| {
                    let size = turn.norm().max(1e-30);
                    let turn = turn / size;
                    turn * turn * size.min(most)
                })
                .sum();
            let alike = &mut self.alike[begins * FINE + fine];
            *alike = *alike * KEPT + sum;
        }
        if begins == self.now.0 {
            self.read(out);
        }
        if begins == LOOKS - 1 {
            let good = |(begins, fine): (usize, usize)| self.alike[begins * FINE + fine].norm();
            let all = (0..LOOKS).flat_map(|b| (0..FINE).map(move |f| (b, f)));
            let best = all.max_by(|a, b| good(*a).total_cmp(&good(*b))).unwrap_or(self.now);
            if good(best) > 1.05 * good(self.now) {
                self.now = best;
                self.read_again();
                self.taker.look_again();
            }
        }
    }

    /// The function that fits best to the bits of one character, if they are
    /// spread like this and the tuning is off by this many carriers.
    ///
    /// `since` counts looks since that character was complete.
    fn fit(&self, long: bool, shift: usize, back: Iq, since: usize) -> Fit {
        let (later, last) = if long { (&LATER[1], 63) } else { (&LATER[0], 31) };
        // The first bit is on the highest carrier.
        let turns: [Iq; CARRIERS] = std::array::from_fn(|bit| {
            let carrier = CARRIERS - 1 - bit;
            // Odd carriers are half a character later. If these are the even
            // ones here, the latest that both have is a character ago.
            let ago = match (shift.is_multiple_of(2), carrier % 2 == 1) {
                (true, true) => 0,
                (true, false) | (false, true) => LOOKS / 2,
                (false, false) => LOOKS,
            };
            let ago = since + ago + (last - usize::from(later[carrier])) * LOOKS;
            self.turn(ago, self.now.1, carrier + shift) * back
        });
        let most = middle(&turns).sqrt() * 1.5;
        let mut bits = turns.map(|turn| {
            let size = turn.norm().max(1e-30);
            -turn.re / size * size.sqrt().min(most)
        });
        let full = turns.iter().map(|t| t.norm().sqrt().min(most)).sum::<f32>().max(1e-30);
        walsh(&mut bits);
        let best = (0..CARRIERS).max_by(|a, b| bits[*a].abs().total_cmp(&bits[*b].abs())).unwrap_or(0);
        let upright = bits[best] >= 0.0;
        let sent = |bit: usize| if ((best & bit).count_ones() % 2 == 1) == upright { 1.0 } else { -1.0 };
        let along: f32 = turns.iter().enumerate().map(|(bit, turn)| turn.re * sent(bit)).sum();
        Fit {
            sure: bits[best].abs() / full - NOISE,
            code: (best | if upright { 0 } else { 64 }) as u8,
            share: along / turns.iter().map(|t| t.norm()).sum::<f32>().max(1e-30),
        }
    }

    /// What was read with other beginnings is of no use for new ones.
    fn read_again(&mut self) {
        let (begins, fine) = self.now;
        let back = Iq::from_polar(1.0, -self.alike[begins * FINE + fine].arg() / 2.0);
        let shifts = 2 * self.reach + 1;
        for n in 0..self.rows.len() {
            for character in (0..Row::LEN).rev() {
                let since = LOOKS - 1 - begins + character * LOOKS;
                let fit = self.fit(n / shifts == 1, n % shifts, back, since);
                self.rows[n].push(fit.sure, fit.sure, fit.code);
            }
        }
    }

    /// One character, whose last bit has just come.
    fn read(&mut self, out: &mut Vec<Char>) {
        let (begins, fine) = self.now;
        let phase = self.alike[begins * FINE + fine].arg() / 2.0;
        let back = Iq::from_polar(1.0, -phase);
        let shifts = 2 * self.reach + 1;
        let found: Vec<_> = (0..self.rows.len()).map(|n| self.fit(n / shifts == 1, n % shifts, back, 0)).collect();
        for (row, fit) in self.rows.iter_mut().zip(&found) {
            row.push(fit.sure, fit.sure, fit.code);
        }
        let all = self.rows.iter().map(Row::sure).enumerate();
        let Some((n, sure)) = all.max_by(|a, b| a.1.total_cmp(&b.1)) else { return };
        if sure < OPEN / 3.0 {
            return;
        }
        let share = found[n].share.clamp(0.01, 0.99);
        self.snr += 0.1 * (share / (1.0 - share) - self.snr);
        let (long, shift) = (n / shifts, n % shifts);
        let delay = if long == 1 { 63 } else { 31 };
        let newest = self.gone as f64 + LONG as f64 / 2.0 - (delay * STEP) as f64 - STEP as f64;
        let line_hz = Self::rate(self.width_hz) / FFT as f32;
        let offset = (shift as f32 - self.reach as f32) * FINE as f32 + fine as f32 - 1.0;
        let offset_hz = offset * line_hz + phase / (2.0 * PI) * Self::rate(self.width_hz) / STEP as f32;
        // Noise in what one look hears of a carrier, times all carriers.
        let snr = self.snr * 1.5 * Self::rate(self.width_hz) / LONG as f32 * CARRIERS as f32 / 2500.0;
        for (code, pos) in self.taker.take(&self.rows[n], newest, STEP as f64, OPEN) {
            let text = char::from(code);
            if text == '\n' || (' '..='~').contains(&text) {
                out.push(Char { pos, text, offset_hz, snr_db: Some(10.0 * snr.log10()) });
            }
        }
    }
}

/// Of all sizes the one in the middle, so that a few strong carriers of others count for little.
fn middle(turns: &[Iq]) -> f32 {
    let mut sizes: Vec<f32> = turns.iter().map(|t| t.norm()).collect();
    let half = sizes.len() / 2;
    *sizes.select_nth_unstable_by(half, f32::total_cmp).1
}

/// How much of each Walsh function is in the values, in place.
fn walsh(values: &mut [f32; CARRIERS]) {
    let mut half = 1;
    while half < CARRIERS {
        for start in (0..CARRIERS).step_by(2 * half) {
            for i in start..start + half {
                (values[i], values[i + half]) = (values[i] + values[i + half], values[i] - values[i + half]);
            }
        }
        half *= 2;
    }
}

impl Engine for Mt63 {
    fn feed(&mut self, samples: &[Iq], out: &mut Vec<Char>) {
        for z in samples {
            self.signal.push_back(*z);
            if self.signal.len() == LONG {
                self.look(out);
                self.signal.drain(..LOOK);
                self.gone += LOOK as u64;
            }
        }
    }

    fn reset(&mut self) {
        *self = Self { fft: self.fft.clone(), ..Self::new(self.width_hz) };
    }
}

#[cfg(test)]
mod tests;
