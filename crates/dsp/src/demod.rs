//! From a channel's raw signal to audio.

use crate::{
    channelizer::{BIN_HZ, Block},
    filter::{Biquad, Decimator},
    stereo::Stereo,
};
use cq_proto::{Iq, Mode};
use std::f32::consts::{PI, TAU};

/// Every demodulator delays the sound by this much.
pub fn delay(audio_rate: u32) -> usize {
    (audio_rate / 1000) as usize
}

#[derive(Clone)]
pub enum Demod {
    /// Sideband and Morse: the filter already did the work.
    Real {
        line: Vec<f32>,
    },
    Envelope {
        thin: Decimator,
        dc: DcBlock,
    },
    Locked {
        pll: Pll,
        thin: Decimator,
        dc: DcBlock,
    },
    Fm(Discriminator, Decimator, DcBlock, Option<Voicing>),
    /// Broadcasts, for people.
    Broadcast(Box<Broadcast>),
}

/// How people hear broadcast FM.
#[derive(Debug, Clone, Copy)]
pub struct Hearing {
    /// Both channels where the station has them.
    pub stereo: bool,
    /// How the stations of this part of the world raise the treble.
    pub treble_us: u32,
}

/// Broadcast FM: the sum of left and right, and half their difference.
#[derive(Clone)]
pub struct Broadcast {
    disc: Discriminator,
    thin: Decimator,
    /// Each for the sum and for the difference, which have to be treated alike.
    dc: [DcBlock; 2],
    voicing: [Voicing; 2],
    stereo: Option<Stereo>,
}

impl Broadcast {
    fn new(iq_rate: u32, audio_rate: u32, thin: Decimator, hearing: Hearing) -> Self {
        let stereo = if hearing.stereo { Stereo::new(iq_rate, audio_rate, delay(audio_rate)) } else { None };
        let voicing = Voicing::broadcast(audio_rate, hearing.treble_us);
        let dc = DcBlock::new(audio_rate);
        let disc = Discriminator::new(iq_rate, 75_000.0);
        Self { disc, thin, dc: [dc.clone(), dc], voicing: [voicing.clone(), voicing], stereo }
    }

    fn run(&mut self, iq: &[Iq], work: &mut Vec<f32>, out: &mut Vec<f32>, side: &mut Vec<f32>) {
        let (start, side_start) = (out.len(), side.len());
        work.extend(iq.iter().map(|z| self.disc.step(*z)));
        self.thin.run(work, out);
        self.finish(0, &mut out[start..]);
        if let Some(stereo) = &mut self.stereo {
            let sum = &out[start..];
            let loud = (sum.iter().map(|x| x * x).sum::<f32>() / sum.len().max(1) as f32).sqrt();
            stereo.run(work, loud, side);
            self.finish(1, &mut side[side_start..]);
        }
    }

    fn finish(&mut self, which: usize, audio: &mut [f32]) {
        if !audio.is_empty() {
            self.dc[which].run(audio);
            audio.iter_mut().for_each(|x| *x = self.voicing[which].step(*x));
        }
    }
}

impl Demod {
    /// Without `hearing` there is no treble cut, which is meant for ears and not for decoders.
    pub fn new(mode: Mode, iq_rate: u32, audio_rate: u32, hearing: Option<Hearing>) -> Self {
        let delay = delay(audio_rate);
        let factor = (iq_rate / audio_rate) as usize;
        let thin = |cutoff| Decimator::new(factor, delay, cutoff);
        let dc = DcBlock::new(audio_rate);
        match mode {
            Mode::Usb | Mode::Lsb | Mode::Cw => Demod::Real { line: vec![0.0; delay] },
            Mode::Am => Demod::Envelope { thin: thin(0.46), dc },
            Mode::Sam => Demod::Locked { pll: Pll::new(iq_rate), thin: thin(0.46), dc },
            Mode::Wfm => {
                // Stops short of the stereo pilot at 19 kHz.
                let cutoff = (17_000.0 / f64::from(audio_rate)).min(0.46);
                match hearing {
                    Some(h) => Demod::Broadcast(Box::new(Broadcast::new(iq_rate, audio_rate, thin(cutoff), h))),
                    None => Demod::Fm(Discriminator::new(iq_rate, 75_000.0), thin(cutoff), dc, None),
                }
            }
            // FM. Digital sound is only measured here, whatever it is sent with.
            _ => {
                let voicing = hearing.map(|_| Voicing::two_way(audio_rate));
                Demod::Fm(Discriminator::new(iq_rate, 5_000.0), thin(0.46), dc, voicing)
            }
        }
    }

    /// Have both channels from now on, or only one. The second fades.
    pub fn want_stereo(&mut self, iq_rate: u32, audio_rate: u32, wanted: bool) {
        let Demod::Broadcast(b) = self else { return };
        match &mut b.stereo {
            Some(stereo) => stereo.want(wanted),
            None if wanted => b.stereo = Stereo::new(iq_rate, audio_rate, delay(audio_rate)),
            None => {}
        }
    }

    pub fn set_treble(&mut self, audio_rate: u32, treble_us: u32) {
        if let Demod::Broadcast(b) = self {
            let to = Voicing::broadcast(audio_rate, treble_us);
            b.voicing.iter_mut().for_each(|v| v.keep = to.keep);
        }
    }

    /// The same station through another filter: its second channel goes on.
    pub fn take_over(&mut self, other: &Self) {
        if let (Demod::Broadcast(new), Demod::Broadcast(old)) = (self, other)
            && let (Some(new), Some(old)) = (&mut new.stereo, &old.stereo)
        {
            new.take_over(old);
        }
    }

    /// `offset_hz` says where in `block` the signal came from. Half the difference between
    /// left and right goes to `side`, or nothing while there is only one channel.
    pub fn run(
        &mut self,
        block: &Block,
        offset_hz: f64,
        iq: &[Iq],
        work: &mut Vec<f32>,
        out: &mut Vec<f32>,
        side: &mut Vec<f32>,
    ) {
        let start = out.len();
        work.clear();
        match self {
            Demod::Real { line } => {
                out.extend_from_slice(line);
                out.extend(iq.iter().map(|z| z.re));
                let tail = out.len() - line.len();
                line.copy_from_slice(&out[tail..]);
                out.truncate(start + iq.len());
            }
            Demod::Envelope { thin, dc } => {
                work.extend(iq.iter().map(|z| z.norm()));
                thin.run(work, out);
                dc.run(&mut out[start..]);
            }
            Demod::Locked { pll, thin, dc } => {
                pll.seek_carrier(block, offset_hz);
                work.extend(iq.iter().map(|z| pll.step(*z)));
                thin.run(work, out);
                dc.run(&mut out[start..]);
            }
            Demod::Broadcast(b) => b.run(iq, work, out, side),
            Demod::Fm(disc, thin, dc, voicing) => {
                work.extend(iq.iter().map(|z| disc.step(*z)));
                thin.run(work, out);
                dc.run(&mut out[start..]);
                if let Some(v) = voicing {
                    out[start..].iter_mut().for_each(|x| *x = v.step(*x));
                }
            }
        }
    }
}

/// Removes the carrier level (AM) or tuning error (FM).
#[derive(Clone)]
pub struct DcBlock {
    keep: f32,
    level: Option<f32>,
}

impl DcBlock {
    fn new(rate: u32) -> Self {
        Self { keep: 1.0 - TAU * 15.0 / rate as f32, level: None }
    }

    fn run(&mut self, audio: &mut [f32]) {
        let mean = audio.iter().sum::<f32>() / audio.len().max(1) as f32;
        let mut level = self.level.unwrap_or(mean);
        for x in audio {
            level += (*x - level) * (1.0 - self.keep);
            *x -= level;
        }
        self.level = Some(level);
    }
}

/// How often to look for a carrier while there is no lock, in blocks of 20 ms.
const SEEK_EVERY: u32 = 25;

/// Follows an AM carrier. While it has no lock the envelope is used instead.
///
/// Whether it has one is judged by the carrier alone, a few hertz wide. Judged by the whole
/// passband, a weak station's noise, or its own voice while the carrier fades, looks like no
/// lock, just when following the carrier helps most.
#[derive(Clone)]
pub struct Pll {
    rate: f32,
    phase: f32,
    /// Radians per sample.
    speed: f32,
    gain: (f32, f32),
    /// What stands still beside the carrier that is followed.
    carrier: Iq,
    narrow: f32,
    /// Averages of its part in phase, of its size, and of the size of everything.
    along: f32,
    carrier_size: f32,
    size: f32,
    average: f32,
    locked: bool,
    /// 1 when the synchronous output is used, 0 for the envelope.
    blend: f32,
    blend_step: f32,
    blocks_unlocked: u32,
}

impl Pll {
    fn new(rate: u32) -> Self {
        let rate = rate as f32;
        let natural = TAU * 8.0 / rate;
        Self {
            rate,
            phase: 0.0,
            speed: 0.0,
            gain: (1.414 * natural, natural * natural),
            carrier: Iq::default(),
            narrow: 1.0 / (0.03 * rate),
            along: 0.0,
            carrier_size: 0.0,
            size: 0.0,
            average: 1.0 / (0.25 * rate),
            locked: false,
            blend: 0.0,
            blend_step: 1.0 / (0.03 * rate),
            blocks_unlocked: SEEK_EVERY - 1,
        }
    }

    /// Without lock, aim at the strongest line near the tuned frequency.
    fn seek_carrier(&mut self, block: &Block, offset_hz: f64) {
        if self.locked {
            self.blocks_unlocked = 0;
            return;
        }
        self.blocks_unlocked += 1;
        // The first time at once. After a fade the carrier is most likely where it was.
        if !self.blocks_unlocked.is_multiple_of(SEEK_EVERY) {
            return;
        }
        let middle = (offset_hz / BIN_HZ).round() as i64;
        let p = |k| block.power_at(k);
        let top = (middle - 20..=middle + 20).max_by(|a, b| p(*a).total_cmp(&p(*b))).unwrap_or(middle);
        let (l, c, r) = (p(top - 1).sqrt(), p(top).sqrt(), p(top + 1).sqrt());
        let part = f64::from((r - l) / (2.0 * (2.0 * c - l - r)).max(1e-20)).clamp(-0.5, 0.5);
        let hz = (top as f64 + part) * BIN_HZ - offset_hz;
        self.speed = TAU * hz as f32 / self.rate;
    }

    fn step(&mut self, z: Iq) -> f32 {
        let (sin, cos) = self.phase.sin_cos();
        let v = z * Iq::new(cos, -sin);
        let size = v.norm();
        let error = v.im / size.max(1e-12);
        self.speed += self.gain.1 * error;
        self.phase += self.speed + self.gain.0 * error;
        self.phase -= TAU * (self.phase / TAU).round();
        self.carrier += (v - self.carrier) * self.narrow;
        self.along += (self.carrier.re - self.along) * self.average;
        self.carrier_size += (self.carrier.norm() - self.carrier_size) * self.average;
        self.size += (size - self.size) * self.average;
        let (steady, share) = if self.locked { (0.5, 0.08) } else { (0.8, 0.25) };
        self.locked = self.along > self.carrier_size * steady && self.along > self.size * share;
        let aim = if self.locked { 1.0 } else { 0.0 };
        self.blend += (aim - self.blend).clamp(-self.blend_step, self.blend_step);
        size + (v.re - size) * self.blend
    }
}

#[derive(Clone)]
pub struct Discriminator {
    last: Iq,
    scale: f32,
}

impl Discriminator {
    /// A swing of `full_hz` reads as 1.
    fn new(rate: u32, full_hz: f32) -> Self {
        Self { last: Iq::default(), scale: rate as f32 / (2.0 * PI * full_hz) }
    }

    fn step(&mut self, z: Iq) -> f32 {
        let turn = z * self.last.conj();
        self.last = z;
        turn.im.atan2(turn.re) * self.scale
    }
}

/// Undoes the treble boost that FM transmitters add.
#[derive(Clone)]
pub struct Voicing {
    keep: f32,
    gain: f32,
    state: f32,
    /// Takes out the inaudible access tones two-way radios send.
    rumble: Option<Biquad>,
}

impl Voicing {
    fn two_way(rate: u32) -> Self {
        // 300 Hz corner; the gain makes 1 kHz come out at its original level.
        Self { gain: 3.48, rumble: Some(Biquad::high_pass(f64::from(rate), 250.0)), ..Self::cut(rate, 530e-6) }
    }

    fn broadcast(rate: u32, treble_us: u32) -> Self {
        Self::cut(rate, treble_us as f32 * 1e-6)
    }

    fn cut(rate: u32, seconds: f32) -> Self {
        Self { keep: (-1.0 / (seconds * rate as f32)).exp(), gain: 1.0, state: 0.0, rumble: None }
    }

    fn step(&mut self, x: f32) -> f32 {
        self.state = x + (self.state - x) * self.keep;
        let y = self.state * self.gain;
        self.rumble.as_mut().map_or(y, |r| r.step(y))
    }
}
