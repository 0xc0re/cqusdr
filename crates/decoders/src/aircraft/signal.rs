//! Finds the bursts that aircraft send: four short pulses, then one bit in each
//! microsecond, told by which half of it carries the pulse.

use cq_proto::Iq;

/// Samples per second.
pub const RATE: u32 = 2_400_000;
/// Places looked at within each sample. Half a bit is then a whole number of them.
pub const FINE: usize = 5;
const HALF_BIT: usize = 6;
/// Samples that go into each value.
const TAPS: usize = 6;
/// The pulses that open a burst, in half bits, and the silence between and after them.
const PULSES: [usize; 4] = [0, 2, 7, 9];
const SILENCE: [usize; 12] = [1, 3, 4, 5, 6, 8, 10, 11, 12, 13, 14, 15];
const OPENING: usize = 16;
pub const LONGEST: usize = 112;
/// From the first pulse to behind the last half bit.
const REACH: usize = (OPENING + 2 * LONGEST) * HALF_BIT;
/// How much stronger the pulses must be than the silence.
const STANDS_OUT: f32 = 1.4;
/// Of places this close together only those that stand out most are worth a try.
const NEAR: usize = 2;
const NEARLY: f32 = 0.7;
/// Samples worked on at a time.
const PIECE: usize = 4096;
/// For each fine place, how much of each sample belongs to half a bit in the middle of
/// them. Worked out by least squares for pulses that came through a receiver 2.1 MHz
/// wide: loud in their own half bit, silent in the ones around it, and little noise.
const SHARP: [[f32; TAPS]; FINE] = [
    [0.003, -0.062, 1.169, -0.064, 0.005, -0.004],
    [0.078, -0.235, 1.105, 0.189, -0.096, 0.035],
    [0.124, -0.302, 0.888, 0.525, -0.219, 0.093],
    [0.093, -0.219, 0.525, 0.888, -0.302, 0.124],
    [0.035, -0.096, 0.189, 1.105, -0.235, 0.078],
];
/// Beyond this it is no signal but a fault.
const LOUDEST: f32 = 1000.0;

/// The strength of the signal through the bits of a burst.
pub struct Burst<'a>(&'a [f32]);

impl Burst<'_> {
    /// Eight bits: how much stronger the first half of each is than the second, and both together.
    pub fn byte(&self, n: usize) -> [(f32, f32); 8] {
        let halves = &self.0[16 * n * HALF_BIT..][..16 * HALF_BIT];
        std::array::from_fn(|i| {
            let (early, late) = (halves[2 * i * HALF_BIT], halves[(2 * i + 1) * HALF_BIT]);
            (early - late, early + late)
        })
    }
}

pub struct Ear {
    re: Vec<f32>,
    im: Vec<f32>,
    /// The strength of the signal at each fine place.
    level: Vec<f32>,
    lead: Vec<f32>,
    /// The fine place that `level` begins with.
    start: u64,
}

impl Ear {
    pub fn new() -> Self {
        Self { re: Vec::new(), im: Vec::new(), level: Vec::new(), lead: Vec::new(), start: 0 }
    }

    /// The next place to be looked at.
    pub fn place(&self) -> u64 {
        self.start
    }

    /// Forgets what it was hearing; `places` went by unheard.
    pub fn skip(&mut self, places: u64) {
        self.start += self.level.len() as u64 + places;
        self.re.clear();
        self.im.clear();
        self.level.clear();
    }

    /// Calls `found` with every place that may begin a burst, and what follows there.
    pub fn hear(&mut self, samples: &[Iq], mut found: impl FnMut(u64, &Burst)) {
        for piece in samples.chunks(PIECE) {
            let sane = |x: f32| if x.abs() < LOUDEST { x } else { 0.0 };
            self.re.extend(piece.iter().map(|z| sane(z.re)));
            self.im.extend(piece.iter().map(|z| sane(z.im)));
            self.measure();
            self.search(&mut found);
        }
    }

    fn measure(&mut self) {
        let fresh = self.re.len().saturating_sub(TAPS - 1);
        if fresh == 0 {
            return;
        }
        let begin = self.level.len();
        self.level.resize(begin + fresh * FINE, 0.0);
        let mut parts = [[0.0; PIECE + TAPS]; 2];
        for (p, taps) in SHARP.iter().enumerate() {
            for (part, from) in parts.iter_mut().zip([&self.re, &self.im]) {
                blend(&mut part[..fresh], from, taps);
            }
            let [re, im] = &parts;
            for ((out, re), im) in self.level[begin + p..].iter_mut().step_by(FINE).zip(re).zip(im) {
                *out = re * re + im * im;
            }
        }
        // In a pass of its own the machine takes several roots at once.
        self.level[begin..].iter_mut().for_each(|x| *x = x.sqrt());
        self.re.drain(..fresh);
        self.im.drain(..fresh);
    }

    fn search(&mut self, found: &mut impl FnMut(u64, &Burst)) {
        let level = &self.level;
        let ready = level.len().saturating_sub(REACH);
        if ready <= 2 * NEAR {
            return;
        }
        self.lead.resize(ready, 0.0);
        let weight = STANDS_OUT * (PULSES.len() - 1) as f32 / SILENCE.len() as f32;
        let pulses = PULSES.map(|half| &level[half * HALF_BIT..][..ready]);
        let silence = SILENCE.map(|half| &level[half * HALF_BIT..][..ready]);
        for (n, lead) in self.lead.iter_mut().enumerate() {
            let quiet = silence.iter().fold(0.0, |sum, x| sum + x[n]);
            let (sum, most) = pulses
                .iter()
                .fold((0.0, 0.0), |(sum, most): (f32, f32), x| (sum + x[n], if x[n] > most { x[n] } else { most }));
            // Without the strongest, or any lone pulse would do.
            *lead = sum - most - weight * quiet;
        }
        for (at, around) in self.lead.windows(2 * NEAR + 1).enumerate() {
            let lead = around[NEAR];
            if lead <= 0.0 || around.iter().any(|other| NEARLY * other > lead) {
                continue;
            }
            let at = at + NEAR;
            found(self.start + at as u64, &Burst(&level[at + OPENING * HALF_BIT..at + REACH]));
        }
        let done = ready - 2 * NEAR;
        self.level.drain(..done);
        self.start += done as u64;
    }
}

/// Each of `out` from as many samples as there are taps.
fn blend(out: &mut [f32], from: &[f32], taps: &[f32; TAPS]) {
    let len = out.len();
    let from: [&[f32]; TAPS] = std::array::from_fn(|j| &from[j..][..len]);
    for (n, out) in out.iter_mut().enumerate() {
        *out = (0..TAPS).fold(0.0, |sum, j| sum + taps[j] * from[j][n]);
    }
}
