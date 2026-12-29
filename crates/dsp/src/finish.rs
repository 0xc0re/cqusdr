//! The listening aids and the gate of a receiver, for sound that was mixed from several
//! places. A [`crate::Channel`] does the same for its own.

use crate::{
    DspError,
    gauge::Gate,
    lineup::{BLOCK, RATE},
    listen::Listen,
};
use cq_proto::{Mode, RxSpec};

/// Applies `clarity` and `quiet_gaps` of a receiver's settings, once, after mixing.
pub struct Finish {
    spec: RxSpec,
    listen: Listen,
    gate: Gate,
}

fn check(spec: &RxSpec) -> Result<RxSpec, DspError> {
    let voice = matches!(spec.mode, Mode::Usb | Mode::Lsb | Mode::Am | Mode::Sam);
    if voice && spec.is_valid() { Ok(*spec) } else { Err(DspError::BadSpec) }
}

impl Finish {
    /// [`DspError::BadSpec`] for any mode but USB, LSB, AM and SAM.
    pub fn new(spec: &RxSpec) -> Result<Self, DspError> {
        Ok(Self { spec: check(spec)?, listen: Listen::new(RATE), gate: Gate::new() })
    }

    /// Other settings, from the next block on. On an error the old ones stay.
    pub fn set_spec(&mut self, spec: &RxSpec) -> Result<(), DspError> {
        self.spec = check(spec)?;
        Ok(())
    }

    /// How many samples the sound comes out later. The same whatever is switched on.
    pub fn delay(&self) -> usize {
        self.listen.delay()
    }

    /// Treat one block of [`crate::lineup::BLOCK`] samples in place. `noise` and
    /// `speaking` are what [`crate::blend::Mixed`] says of it, and `side` is as long as
    /// `audio` or empty. With None for `noise` the gate stays open, whatever `speaking`
    /// says, and the level control works as if there were no noise. Sound of any other
    /// length is left alone.
    pub fn run(&mut self, noise: Option<f32>, speaking: bool, audio: &mut [f32], side: &mut [f32]) {
        if audio.len() != BLOCK || !(side.is_empty() || side.len() == BLOCK) {
            return;
        }
        let RxSpec { mode, clarity, quiet_gaps, .. } = self.spec;
        // The gate asks how far a signal stands out, which was decided before.
        let stands_out = speaking || noise.is_none();
        self.gate.update(mode, if stands_out { f32::INFINITY } else { 0.0 });
        self.listen.run(mode, clarity, noise.unwrap_or(0.0), audio, side);
        self.gate.run(quiet_gaps, audio, side, RATE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blend::voices::{Take, noise, power, scaled, sum};
    use cq_proto::Clarity;

    fn spec(quiet_gaps: bool) -> RxSpec {
        RxSpec { quiet_gaps, ..RxSpec::new(7_100_000.0, Mode::Lsb) }
    }

    /// Loudness of what comes out, over the last second.
    fn ends_with(finish: &mut Finish, noise: Option<f32>, speaking: bool, sound: &[f32]) -> f32 {
        let mut out = sound.to_vec();
        out.as_chunks_mut::<BLOCK>().0.iter_mut().for_each(|b| finish.run(noise, speaking, b, &mut []));
        power(&out[out.len() - RATE as usize..]).sqrt()
    }

    #[test]
    fn only_voice_modes_are_taken() {
        for mode in [Mode::Usb, Mode::Lsb, Mode::Am, Mode::Sam] {
            assert!(Finish::new(&RxSpec::new(7e6, mode)).is_ok());
        }
        let mut finish = Finish::new(&spec(true)).expect("good settings");
        for bad in [RxSpec::new(7e6, Mode::Cw), RxSpec::new(7e6, Mode::Fm), RxSpec { low_hz: f32::NAN, ..spec(false) }]
        {
            assert!(Finish::new(&bad).is_err());
            assert_eq!(finish.set_spec(&bad), Err(DspError::BadSpec));
            assert_eq!(finish.spec, spec(true));
        }
    }

    #[test]
    fn the_gate_closes_on_known_noise_only() {
        let hiss = scaled(&noise(1, 3 * RATE as usize), 0.01);
        let mut finish = Finish::new(&spec(true)).expect("good settings");
        assert!(ends_with(&mut finish, Some(0.01), true, &hiss) > 0.005);
        assert_eq!(ends_with(&mut finish, Some(0.01), false, &hiss), 0.0);
        assert!(ends_with(&mut finish, None, false, &hiss) > 0.005);
        finish.set_spec(&spec(false)).expect("good settings");
        assert!(ends_with(&mut finish, Some(0.01), false, &hiss) > 0.005);
    }

    #[test]
    fn a_voice_comes_out_equally_loud_and_noise_stays_low() {
        let len = 10 * RATE as usize;
        let voice = Take::new(1, len).plain();
        let mut loud = Vec::new();
        for level in [0.001, 0.02, 0.3] {
            let sound = scaled(&sum(&scaled(&voice, 10.0), &noise(2, len)), level * 0.1);
            let mut finish = Finish::new(&spec(false)).expect("good settings");
            loud.push(ends_with(&mut finish, Some(level * 0.1), true, &sound));
            let hiss = scaled(&noise(3, len), level * 0.1);
            let mut finish = Finish::new(&spec(false)).expect("good settings");
            assert!(ends_with(&mut finish, Some(level * 0.1), false, &hiss) < 0.05);
        }
        println!("{loud:.3?}");
        assert!(loud.iter().all(|l| (l / loud[0] - 1.0).abs() < 0.1 && (0.03..0.4).contains(l)));
    }

    #[test]
    fn both_channels_are_treated_alike_and_late_by_the_same() {
        let len = 4 * RATE as usize;
        let mut spec = spec(false);
        spec.clarity = Clarity { noise: 60, tone: 50, level: 50, whistle: true };
        let mut finish = Finish::new(&spec).expect("good settings");
        let mut audio = scaled(&Take::new(1, len).plain(), 0.1);
        let mut side = scaled(&audio, 0.5);
        for (a, s) in audio.as_chunks_mut::<BLOCK>().0.iter_mut().zip(side.as_chunks_mut::<BLOCK>().0) {
            finish.run(Some(0.001), true, a, s);
        }
        assert!(power(&audio) > 1e-4);
        assert!(audio.iter().zip(&side).all(|(a, s)| (0.5 * a - s).abs() < 1e-3));

        let mut finish = Finish::new(&RxSpec { clarity: Clarity::RAW, ..spec }).expect("good settings");
        let mut click = vec![0.0; 8 * BLOCK];
        click[BLOCK] = 0.01;
        click.as_chunks_mut::<BLOCK>().0.iter_mut().for_each(|b| finish.run(Some(0.001), true, b, &mut []));
        let at = (0..click.len()).max_by(|a, b| click[*a].abs().total_cmp(&click[*b].abs())).expect("it is not empty");
        assert_eq!(at, BLOCK + finish.delay());
    }

    #[test]
    fn a_wrong_length_is_left_alone() {
        let mut finish = Finish::new(&spec(true)).expect("good settings");
        let (mut audio, mut side) = (vec![0.1; 1000], vec![0.1; 7]);
        finish.run(Some(0.1), false, &mut audio, &mut []);
        finish.run(Some(0.1), false, &mut audio[..BLOCK], &mut side);
        assert!(audio.iter().chain(&side).all(|x| *x == 0.1));
    }
}
