//! Filter design and the decimating low-pass used after demodulation.

use crate::fft::Transform;
use cq_proto::Iq;
use std::f64::consts::PI;

/// How far outside the passband edge the channel filter needs to reach full
/// rejection, in hertz.
pub const HALF_TRANSITION_HZ: f64 = 110.0;
const REJECTION_DB: f64 = 70.0;

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..40 {
        term *= (x / 2.0 / f64::from(k)).powi(2);
        sum += term;
    }
    sum
}

/// Kaiser window value at `x`, which runs from -1 to 1.
fn kaiser(x: f64, rejection_db: f64) -> f64 {
    let beta = 0.1102 * (rejection_db - 8.7);
    bessel_i0(beta * (1.0 - x * x).max(0.0).sqrt()) / bessel_i0(beta)
}

fn sinc(x: f64) -> f64 {
    if x == 0.0 { 1.0 } else { (PI * x).sin() / (PI * x) }
}

/// Gain for each of `len` bins (in FFT order) of a zero-delay band-pass at
/// sample rate `rate`. Its impulse response reaches `len / 4` samples each way,
/// which is exactly the overlap the channelizer provides.
pub fn band_pass(len: usize, rate: f64, low_hz: f64, high_hz: f64) -> Vec<f32> {
    let reach = (len / 4) as i64;
    let width = (high_hz - low_hz) / rate;
    let middle = (high_hz + low_hz) / 2.0 / rate;
    let mut taps = vec![Iq::default(); len];
    for i in -reach..=reach {
        let x = i as f64;
        let h = width * sinc(width * x) * kaiser(x / reach as f64, REJECTION_DB);
        let turn = 2.0 * PI * middle * x;
        taps[i.rem_euclid(len as i64) as usize] = Iq::new((h * turn.cos()) as f32, (h * turn.sin()) as f32);
    }
    Transform::forward(len).run(&mut taps);
    let peak = taps.iter().fold(0.0_f32, |a, t| a.max(t.re));
    taps.iter().map(|t| t.re / peak).collect()
}

/// Low-pass that keeps one sample in `factor`. The delay is `delay` output samples.
#[derive(Clone)]
pub struct Decimator {
    factor: usize,
    taps: Vec<f32>,
    /// The last `taps.len() - 1` inputs, then room for the current block.
    line: Vec<f32>,
}

impl Decimator {
    /// `cutoff` is a fraction of the output rate.
    pub fn new(factor: usize, delay: usize, cutoff: f64) -> Self {
        let reach = (factor * delay) as f64;
        let width = 2.0 * cutoff / factor as f64;
        let mut taps: Vec<f32> = (0..=2 * factor * delay)
            .map(|i| {
                let x = i as f64 - reach;
                (width * sinc(width * x) * kaiser(x / reach, 60.0)) as f32
            })
            .collect();
        let sum: f32 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        let line = vec![0.0; taps.len() - 1];
        Self { factor, taps, line }
    }

    /// `input` must hold a whole number of output samples.
    pub fn run(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let keep = self.taps.len() - 1;
        self.line.extend_from_slice(input);
        out.extend((0..input.len() / self.factor).map(|i| dot(&self.line[i * self.factor..][..=keep], &self.taps)));
        let used = self.line.len() - keep;
        self.line.copy_within(used.., 0);
        self.line.truncate(keep);
    }
}

/// Summed in lanes, because the compiler may not reorder a plain float sum.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut lanes = [0.0_f32; 8];
    let ((a8, a_rest), (b8, b_rest)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    let rest: f32 = a_rest.iter().zip(b_rest).map(|(x, y)| x * y).sum();
    for (x, y) in a8.iter().zip(b8) {
        for i in 0..8 {
            lanes[i] += x[i] * y[i];
        }
    }
    rest + lanes.iter().sum::<f32>()
}

/// Second-order filter section.
#[derive(Clone, Copy)]
pub struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    s: [f32; 2],
}

impl Biquad {
    fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        Self { b: b.map(|v| (v / a[0]) as f32), a: [(a[1] / a[0]) as f32, (a[2] / a[0]) as f32], s: [0.0; 2] }
    }

    fn angle(rate: f64, hz: f64, q: f64) -> (f64, f64) {
        let w = 2.0 * PI * hz / rate;
        (w.cos(), w.sin() / (2.0 * q))
    }

    pub fn high_pass(rate: f64, hz: f64) -> Self {
        let (c, alpha) = Self::angle(rate, hz, std::f64::consts::FRAC_1_SQRT_2);
        Self::new([(1.0 + c) / 2.0, -1.0 - c, (1.0 + c) / 2.0], [1.0 + alpha, -2.0 * c, 1.0 - alpha])
    }

    pub fn notch(rate: f64, hz: f64, width_hz: f64) -> Self {
        let (c, alpha) = Self::angle(rate, hz, hz / width_hz);
        Self::new([1.0, -2.0 * c, 1.0], [1.0 + alpha, -2.0 * c, 1.0 - alpha])
    }

    pub fn lift(rate: f64, hz: f64, q: f64, gain_db: f64) -> Self {
        let (c, alpha) = Self::angle(rate, hz, q);
        let g = 10.0_f64.powf(gain_db / 40.0);
        Self::new([1.0 + alpha * g, -2.0 * c, 1.0 - alpha * g], [1.0 + alpha / g, -2.0 * c, 1.0 - alpha / g])
    }

    /// Take over the settings of another filter without a jump.
    pub fn retune(&mut self, to: Biquad) {
        (self.b, self.a) = (to.b, to.a);
    }

    pub fn step(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.s[0];
        self.s[0] = self.b[1] * x - self.a[0] * y + self.s[1];
        self.s[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}
