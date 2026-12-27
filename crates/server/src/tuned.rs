//! Where everybody is tuned, for the marks on each other's waterfalls. Only
//! frequencies and modes: nobody can tell from it who somebody is.

use crate::{lock, votes::ListenerId};
use cq_proto::{Mode, Role, RxSpec, message::TunedSpot, privacy::Topic};
use std::{collections::HashMap, sync::Mutex};

/// More marks than this would hide the waterfall.
const MOST: usize = 100;
/// Receivers this close stand together, in hertz.
const SAME_HZ: f64 = 50.0;

#[derive(Default)]
pub struct Tuned {
    all: Mutex<HashMap<ListenerId, Place>>,
}

struct Place {
    band: String,
    receivers: Vec<Receiver>,
}

struct Receiver {
    freq_hz: f64,
    mode: Mode,
    decoder: Option<String>,
    /// Only the owner can open some decoders, so a mark with one would say who it is.
    owner_only: bool,
}

impl Tuned {
    pub fn tell<'a>(
        &self,
        who: ListenerId,
        band: &str,
        receivers: impl Iterator<Item = (&'a RxSpec, Option<(&'a str, Topic)>)>,
    ) {
        let receivers = receivers.map(|(spec, decoder)| Receiver {
            freq_hz: spec.freq_hz,
            mode: spec.mode,
            decoder: decoder.map(|(id, _)| id.into()),
            owner_only: decoder.is_some_and(|(_, topic)| !topic.default_visibility().allows(Role::Visitor)),
        });
        let receivers = receivers.collect();
        lock(&self.all).insert(who, Place { band: band.into(), receivers });
    }

    pub fn gone(&self, who: ListenerId) {
        lock(&self.all).remove(&who);
    }

    /// Where the others on this band are, from low to high, as far as this role may know.
    pub fn others(&self, who: ListenerId, band: &str, role: Role) -> Vec<TunedSpot> {
        let all = lock(&self.all);
        let others = all.iter().filter(|(id, p)| **id != who && p.band == band);
        let mut each: Vec<_> = others
            .flat_map(|(id, p)| p.receivers.iter().map(move |r| (*id, r)))
            .filter(|(_, r)| role == Role::Owner || !r.owner_only)
            .collect();
        // By listener last, so that the same people always give the same answer.
        each.sort_by(|(a, x), (b, y)| {
            let order = |r: &Receiver| r.mode as u8;
            x.freq_hz.total_cmp(&y.freq_hz).then_with(|| (order(x), &x.decoder, a).cmp(&(order(y), &y.decoder, b)))
        });
        let mut spots: Vec<(TunedSpot, Vec<ListenerId>)> = Vec::new();
        for (id, Receiver { freq_hz, mode, decoder, .. }) in each {
            let near = |s: &TunedSpot| s.mode == *mode && s.decoder == *decoder && freq_hz - s.freq_hz < SAME_HZ;
            let room = spots.len() < MOST;
            match spots.iter_mut().rev().take(8).find(|(s, _)| near(s)) {
                // Someone with two receivers there is still one person.
                Some((_, people)) if people.contains(&id) => {}
                Some((spot, people)) => {
                    spot.count += 1;
                    people.push(id);
                }
                None if room => {
                    let spot = TunedSpot { freq_hz: *freq_hz, mode: *mode, decoder: decoder.clone(), count: 1 };
                    spots.push((spot, vec![id]));
                }
                None => break,
            }
        }
        spots.into_iter().map(|(spot, _)| spot).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyone_sees_the_others_on_their_band() {
        let tuned = Tuned::default();
        let at = |hz: f64, mode| RxSpec::new(hz, mode);
        let (a, b, c) = (at(7.2e6, Mode::Lsb), at(7.200_02e6, Mode::Lsb), at(7.074e6, Mode::Usb));
        tuned.tell(1, "40m", [(&a, None)].into_iter());
        tuned.tell(2, "40m", [(&b, None), (&b, None), (&c, Some(("ft8", Topic::HamContact)))].into_iter());
        tuned.tell(3, "40m", [(&a, None)].into_iter());
        tuned.tell(4, "20m", [(&a, None)].into_iter());
        let seen = |who| -> Vec<_> {
            tuned.others(who, "40m", Role::Visitor).into_iter().map(|s| (s.freq_hz, s.decoder, s.count)).collect()
        };
        assert_eq!(seen(1), [(7.074e6, Some("ft8".into()), 1), (7.2e6, None, 2)]);
        assert_eq!(seen(2), [(7.2e6, None, 2)]);
        tuned.gone(2);
        assert_eq!(seen(1), [(7.2e6, None, 1)]);
        assert!(tuned.others(4, "20m", Role::Visitor).is_empty());
    }

    #[test]
    fn visitors_do_not_see_what_only_the_owner_can_open() {
        let tuned = Tuned::default();
        let (secret, open) = (RxSpec::new(144.39e6, Mode::Fm), RxSpec::new(145e6, Mode::Fm));
        let packet = Some(("aprs", Topic::PositionReport));
        tuned.tell(1, "2m", [(&secret, packet), (&open, None)].into_iter());
        let seen = |role| -> Vec<_> { tuned.others(2, "2m", role).into_iter().map(|s| s.freq_hz).collect() };
        assert_eq!(seen(Role::Visitor), [145e6]);
        assert_eq!(seen(Role::Owner), [144.39e6, 145e6]);
    }

    #[test]
    fn a_crowd_does_not_grow_the_answer() {
        let tuned = Tuned::default();
        for n in 0..300_u32 {
            tuned.tell(n.into(), "40m", [(&RxSpec::new(7e6 + f64::from(n) * 1000.0, Mode::Cw), None)].into_iter());
        }
        assert_eq!(tuned.others(999, "40m", Role::Visitor).len(), MOST);
    }
}
