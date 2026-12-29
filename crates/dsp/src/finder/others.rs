//! Everything that isn't a voice on a side band: FT8, broadcasters, two-way radio, data and Morse.

use super::{Picture, db, mean, overlaps, round_to};
use crate::{
    bandplan::{
        Fixed, Place, aircraft_channel, broadcast_channel, fixed_at, fixed_channels, is_beacon, is_broadcast, is_ham,
        place, tones_at, two_way_channel,
    },
    channelizer::BIN_HZ,
};
use cq_proto::{Mode, Signal};

impl Picture {
    /// FT8 and its relatives: several signals at once, each of tones that take turns.
    pub(super) fn ft8(&self, dial: f64) -> Option<Signal> {
        let (decoder, low, high) = tones_at(dial)?;
        let (from, to) = (self.bin(dial + low), self.bin(dial + high));
        let e = &self.excess;
        let filled = (from..to).filter(|&i| e[i] > 4.0).count();
        // A steady tone shows in about two bins' worth. These wander over more.
        let wandering =
            |i: usize| e[i - 3..=i + 3].iter().map(|x| (x - 1.0).max(0.0)).sum::<f32>() > 2.45 * (e[i] - 1.0);
        let is_top = |i: usize| e[i] > 4.0 && e[i - 2..=i + 2].iter().all(|x| *x <= e[i]);
        let signals = (from..to).filter(|&i| is_top(i) && wandering(i)).count();
        if filled < 4 || signals < 2 || (filled >= 12 && self.is_talk(from, to)) {
            return None;
        }
        let top = e[from..to].iter().fold(0.0_f32, |a, b| a.max(*b));
        let place = match decoder {
            "ft4" => "on the usual FT4 frequency",
            "js8" => "on the usual JS8 frequency",
            _ => "on the usual FT8 frequency",
        };
        let signal = self.signal(dial, (100.0, 3000.0), db(top), Some(Mode::Usb), &[place, "narrow tones"]);
        Some(Signal { decoder: Some(decoder.to_string()), ..signal })
    }

    /// Speech comes and goes, and over some seconds it fills its place smoothly.
    /// Many narrow signals side by side stay rugged.
    fn is_talk(&self, from: usize, to: usize) -> bool {
        const AROUND: usize = 6;
        let strong = || (from..to).filter(|&i| self.excess[i] > 4.0);
        let rhythm = strong().map(|i| self.excess[i] * self.restless[i]).sum::<f32>()
            / strong().map(|i| self.excess[i]).sum::<f32>();
        let level = |i: usize| db(self.excess[i].max(1.0));
        let off = |i: usize| level(i) - (i - AROUND..=i + AROUND).map(level).sum::<f32>() / (2 * AROUND + 1) as f32;
        let rugged = ((from..to).map(|i| off(i).powi(2)).sum::<f32>() / (to - from) as f32).sqrt();
        rhythm > 3.5 && rugged < 3.3
    }

    /// Channels with one use only, whenever something fills them.
    fn data(&self, usable: (usize, usize), taken: &mut Vec<(usize, usize)>, found: &mut Vec<Signal>) {
        for channel in fixed_channels(self.hz(usable.0), self.hz(usable.1)) {
            let part = |low: f64, high: f64| &self.excess[self.bin(channel.hz + low)..self.bin(channel.hz + high)];
            let reach = channel.filled_hz;
            let inside = part(-reach, reach);
            let beside = mean(part(-12_500.0, -9_500.0)).max(mean(part(9_500.0, 12_500.0)));
            // A steady tone is strong in the middle only.
            let filled = inside.iter().filter(|e| **e > 1.8).count() * 3 > inside.len();
            if !filled || mean(inside) < 2.5 || mean(inside) < 2.0 * beside {
                continue;
            }
            found.push(self.fixed(channel, db(mean(inside))));
            taken.push((self.bin(channel.hz - 12_500.0), self.bin(channel.hz + 12_500.0)));
        }
    }

    fn fixed(&self, channel: &Fixed, snr: f32) -> Signal {
        let why = ["on a channel for data only", "fills its channel"];
        let signal = self.signal(channel.hz, channel.mode.default_passband(), snr, Some(channel.mode), &why);
        Signal { decoder: Some(channel.decoder.to_string()), ..signal }
    }

    /// AM stations: a strong carrier with sound on both sides. Data channels
    /// come first, because what is sent there can look the same.
    pub(super) fn carriers(&self, usable: (usize, usize), taken: &mut Vec<(usize, usize)>, found: &mut Vec<Signal>) {
        self.data(usable, taken, found);
        let e = &self.excess;
        let mut tops: Vec<usize> =
            (usable.0.max(100)..usable.1.min(e.len() - 100)).filter(|&i| e[i] > 20.0 && self.is_peak(i)).collect();
        tops.sort_by(|a, b| e[*b].total_cmp(&e[*a]));
        for i in tops {
            if overlaps(taken, i - 100, i + 100) {
                continue;
            }
            let hz = self.first_hz + f64::from(self.exact(i)) * BIN_HZ;
            let (left, right) = (mean(&e[i - 100..i - 10]), mean(&e[i + 10..i + 100]));
            let sound = left.min(right);
            if left.max(right) > 8.0 * sound || e[i] < 8.0 * sound {
                continue;
            }
            let (hz, place) = if place(hz) == Place::Aircraft {
                // Shorter than half a second is data.
                if sound < 1.6 || self.restless[i] > 15.0 {
                    continue;
                }
                (aircraft_channel(hz), "in the aircraft band")
            } else if is_broadcast(hz) {
                // Carriers fade, but only interference comes in pulses.
                let on_channel = broadcast_channel(hz).filter(|_| sound > 1.3 && self.restless[i] < 7.0);
                // Some pay no heed to channels. Then only the clearest will do.
                let anywhere = (sound > 3.0 && e[i] > 100.0 && self.restless[i] < 3.0 && !is_ham(hz) && hz > 2e6)
                    .then(|| round_to(hz, 100.0));
                let Some(hz) = on_channel.or(anywhere) else { continue };
                (hz, "in a broadcast band")
            } else {
                continue;
            };
            let why = [place, "steady carrier with sound on both sides"];
            found.push(match fixed_at(hz) {
                Some(channel) => self.fixed(channel, db(sound)),
                None => self.signal(hz, Mode::Am.default_passband(), db(e[i]), Some(Mode::Am), &why),
            });
            taken.push((i.saturating_sub(200), i + 200));
        }
    }

    /// Broadcast FM. Stations are found by channel, because digital copies of
    /// the sound on both sides of many make them look much wider than they are.
    pub(super) fn stations(&self, usable: (usize, usize), taken: &mut Vec<(usize, usize)>, found: &mut Vec<Signal>) {
        if self.power.is_empty() || usable.1 <= usable.0 {
            return;
        }
        let mut quiet = self.power[usable.0..usable.1].to_vec();
        let i = quiet.len() / 50;
        let floor = quiet.select_nth_unstable_by(i, f32::total_cmp).1.max(1e-30);
        let (first, last) = (self.hz(usable.0), self.hz(usable.1));
        let strength = |hz: f64, low: f64, high: f64| {
            let (from, to) = (hz + low, hz + high);
            (from >= first && to <= last).then(|| mean(&self.power[self.bin(from)..self.bin(to)]) / floor)
        };
        let core = |hz: f64| strength(hz, -60_000.0, 60_000.0).unwrap_or(0.0);
        let mut hz = (first / 100_000.0).ceil() * 100_000.0;
        while hz <= last {
            let here = core(hz);
            let beside = (1..=3).map(|n| f64::from(n) * 100_000.0);
            let stronger = beside.flat_map(|d| [(d, core(hz - d)), (d, core(hz + d))]).any(|(d, other)| {
                // Right beside a station lies its own edge, a little further its digital copy.
                if d < 150_000.0 { other >= here } else { other > here * 8.0 }
            });
            if place(hz) == Place::BroadcastFm && db(here) > 10.0 && !stronger {
                let side = |low: f64, high: f64| strength(hz, low, high).filter(|s| *s > 4.0 && *s < here / 4.0);
                let copies = (side(-190_000.0, -135_000.0), side(135_000.0, 190_000.0));
                let hd = matches!(copies, (Some(a), Some(b)) if a.max(b) < a.min(b) * 8.0);
                found.push(self.station(hz, here, hd));
            }
            hz += 100_000.0;
        }
        taken.extend(found.iter().filter(|s| s.mode == Some(Mode::Wfm)).map(|s| {
            let reach = |d: f64| self.bin((s.freq_hz + d).clamp(first, last));
            (reach(-200_000.0), reach(200_000.0))
        }));
    }

    fn station(&self, hz: f64, power: f32, hd: bool) -> Signal {
        let why = ["in the FM broadcast band", "as wide as a station", "sends HD Radio too"];
        self.signal(hz, Mode::Wfm.default_passband(), db(power), Some(Mode::Wfm), &why[..if hd { 3 } else { 2 }])
    }

    /// Two-way radio: FM on a channel.
    pub(super) fn two_way(&self, from: usize, to: usize, snr: f32) -> Option<Signal> {
        let width = (to - from) as f64 * BIN_HZ;
        if !(3_000.0..20_000.0).contains(&width) || snr <= 6.0 {
            return None;
        }
        let part = &self.excess[from..to];
        let total: f32 = part.iter().sum();
        let balance: f32 = part.iter().enumerate().map(|(i, e)| i as f32 * e).sum::<f32>() / total;
        let hz = self.hz(from) + f64::from(balance) * BIN_HZ;
        if let Some(channel) = fixed_at(hz) {
            return Some(self.fixed(channel, snr));
        }
        // Nobody says anything in less than half a second. That is data.
        let rhythm = part.iter().zip(&self.restless[from..to]).map(|(e, r)| e * r).sum::<f32>() / total;
        if rhythm > 15.0 {
            return None;
        }
        let hz = two_way_channel(hz);
        let why = ["as wide as a two-way radio", "FM is usual here"];
        Some(self.signal(hz, Mode::Fm.default_passband(), snr, Some(Mode::Fm), &why))
    }

    /// Morse: a thin line, switched on and off, in the Morse section.
    pub(super) fn morse(&self, usable: (usize, usize), taken: &[(usize, usize)], found: &mut Vec<Signal>) {
        let e = &self.excess;
        for i in usable.0.max(20)..usable.1.min(e.len() - 20) {
            let hz = self.first_hz + f64::from(self.exact(i)) * BIN_HZ;
            // Receivers often have a spur on whole 100 kHz, where bands begin and nobody sends.
            let nobody = is_beacon(hz) || (hz - round_to(hz, 100_000.0)).abs() < 60.0;
            if e[i] < 10.0 || !self.is_peak(i) || place(hz) != Place::Morse || nobody || overlaps(taken, i, i + 1) {
                continue;
            }
            // Teletype is two tones 170 Hz apart.
            let twin = |j: usize| {
                let apart = (self.exact(j) - self.exact(i)).abs() * BIN_HZ as f32;
                self.is_peak(j) && e[j] > e[i] / 10.0 && e[j] < e[i] * 10.0 && (apart - 170.0).abs() < 12.0
            };
            if (i - 8..i - 5).chain(i + 6..i + 9).any(twin) {
                continue;
            }
            let alone = e[i] > 5.0 * mean(&e[i - 14..i - 6]).max(mean(&e[i + 6..i + 14]));
            if alone && self.flutter[i] > 0.25 && self.restless[i] < 20.0 {
                let why = ["in the Morse section", "thin tone switching on and off"];
                let pass = Mode::Cw.default_passband();
                found.push(self.signal(round_to(hz, 10.0), pass, db(e[i]), Some(Mode::Cw), &why));
            }
        }
    }
}
