//! Where the station is, how far away something else is, and when the sun rises.

use crate::reports::station::is_grid;
use serde::Serialize;

const EARTH_KM: f64 = 6371.0;
const DAY_MS: u64 = 86_400_000;
/// The sun's upper edge touches the horizon while its middle is this far from
/// overhead, with what the air bends.
const HORIZON: f64 = 90.833;
/// Days from 1970 to noon of 1 January 2000.
const J2000_DAYS: f64 = 10_957.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub lat: f64,
    pub lon: f64,
}

/// The sun on one day: minutes after midnight UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "SunToday"))]
#[serde(tag = "day", rename_all = "snake_case")]
pub enum Sun {
    Usual {
        rise: u16,
        set: u16,
    },
    /// It stays up.
    AlwaysLight,
    /// It stays down.
    AlwaysDark,
}

impl Place {
    pub fn new(lat: f64, lon: f64) -> Option<Self> {
        let possible = (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon);
        possible.then_some(Self { lat, lon })
    }

    /// The middle of a grid square of four or six characters.
    pub fn of_grid(grid: &str) -> Option<Self> {
        if !is_grid(grid) {
            return None;
        }
        let b = grid.to_ascii_uppercase().into_bytes();
        let part = |i: usize, zero: u8| f64::from(b[i] - zero);
        let (mut lon, mut lat) = (part(0, b'A') * 20.0 + part(2, b'0') * 2.0, part(1, b'A') * 10.0 + part(3, b'0'));
        if b.len() == 6 {
            lon += (part(4, b'A') + 0.5) / 12.0;
            lat += (part(5, b'A') + 0.5) / 24.0;
        } else {
            lon += 1.0;
            lat += 0.5;
        }
        Some(Self { lat: lat - 90.0, lon: lon - 180.0 })
    }

    /// Of the square of two by one degrees, such as JO62, that everyone may know.
    pub fn middle_of_square(self) -> Self {
        Self { lat: self.lat.floor() + 0.5, lon: (self.lon / 2.0).floor() * 2.0 + 1.0 }
    }

    pub fn km_to(self, other: Self) -> f64 {
        let (a, b) = (self.lat.to_radians(), other.lat.to_radians());
        let across = (other.lon - self.lon).to_radians();
        let h = ((b - a) / 2.0).sin().powi(2) + a.cos() * b.cos() * (across / 2.0).sin().powi(2);
        2.0 * EARTH_KM * h.clamp(0.0, 1.0).sqrt().asin()
    }

    /// As a point on a globe of radius one.
    pub fn on_globe(self) -> [f64; 3] {
        let (lat, lon) = (self.lat.to_radians(), self.lon.to_radians());
        [lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin()]
    }

    /// Good to about two minutes, with the usual short formulas of the
    /// Astronomical Almanac.
    pub fn sun(self, now_ms: u64) -> Sun {
        // Noon here, in days since 2000. Near enough: the sun moves little in a day.
        let day = (now_ms / DAY_MS) as f64 + 0.5 - self.lon / 360.0 - J2000_DAYS;
        let mean_longitude = (280.460 + 0.985_647_4 * day).rem_euclid(360.0);
        let anomaly = (357.528 + 0.985_600_3 * day).to_radians();
        let longitude = (mean_longitude + 1.915 * anomaly.sin() + 0.020 * (2.0 * anomaly).sin()).to_radians();
        let tilt = (23.439 - 0.000_000_4 * day).to_radians();
        let declination = (tilt.sin() * longitude.sin()).asin();
        let ascension = (tilt.cos() * longitude.sin()).atan2(longitude.cos()).to_degrees();
        // How far a sundial is ahead of the clock.
        let ahead = (mean_longitude - ascension + 180.0).rem_euclid(360.0) - 180.0;
        let noon = 720.0 - 4.0 * (self.lon + ahead);

        let lat = self.lat.clamp(-89.9, 89.9).to_radians();
        let cos_half_day =
            (HORIZON.to_radians().cos() - lat.sin() * declination.sin()) / (lat.cos() * declination.cos());
        if cos_half_day <= -1.0 {
            return Sun::AlwaysLight;
        }
        if cos_half_day >= 1.0 {
            return Sun::AlwaysDark;
        }
        let half_day = 4.0 * cos_half_day.acos().to_degrees();
        let clock = |minute: f64| (minute.round() as i64).rem_euclid(1440) as u16;
        Sun::Usual { rise: clock(noon - half_day), set: clock(noon + half_day) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JUNE_21: u64 = 20_625 * DAY_MS;
    const DECEMBER_21: u64 = 20_808 * DAY_MS;

    #[test]
    fn grid_squares_have_a_middle() {
        let at = |grid| Place::of_grid(grid).expect("a grid square");
        assert_eq!((at("FN42").lat, at("FN42").lon), (42.5, -71.0));
        let small = at("JO62qm");
        assert!((small.lat - 52.52).abs() < 0.03 && (small.lon - 13.375).abs() < 0.03, "{small:?}");
        for bad in ["", "F", "ZZ99", "FN4", "FN42z", "é9é"] {
            assert_eq!(Place::of_grid(bad), None, "{bad}");
        }
    }

    #[test]
    fn distances_are_right() {
        let (paris, new_york) = (Place { lat: 48.857, lon: 2.352 }, Place { lat: 40.713, lon: -74.006 });
        assert!((paris.km_to(new_york) - 5837.0).abs() < 15.0);
        assert_eq!(paris.km_to(paris), 0.0);
        assert!((Place { lat: 0.0, lon: 179.5 }.km_to(Place { lat: 0.0, lon: -179.5 }) - 111.2).abs() < 0.5);
        assert_eq!((Place::new(f64::NAN, 0.0), Place::new(0.0, 181.0)), (None, None));
    }

    #[test]
    fn the_sun_keeps_to_the_almanac() {
        let near = |place: Place, day, rise: i32, set: i32| {
            let Sun::Usual { rise: r, set: s } = place.sun(day) else { panic!("it rises") };
            assert!((i32::from(r) - rise).abs() <= 3 && (i32::from(s) - set).abs() <= 3, "{r} {s}");
        };
        // Greenwich, 21 June 2026: 04:43 and 21:21 summer time. 21 December: 08:04 and 15:53.
        near(Place { lat: 51.48, lon: 0.0 }, JUNE_21, 3 * 60 + 43, 20 * 60 + 21);
        near(Place { lat: 51.48, lon: 0.0 }, DECEMBER_21, 8 * 60 + 4, 15 * 60 + 53);
        // Sydney, 21 December: 05:41 and 20:05, eleven hours ahead, so the evening before.
        near(Place { lat: -33.87, lon: 151.21 }, DECEMBER_21, 18 * 60 + 41, 9 * 60 + 5);
        // Denver, 21 June: 05:32 and 20:31, six hours behind.
        near(Place { lat: 39.74, lon: -104.99 }, JUNE_21, 11 * 60 + 32, 2 * 60 + 31);
    }

    #[test]
    fn far_north_and_south_it_stays_up_or_down() {
        let (north, south) = (Place { lat: 78.2, lon: 15.6 }, Place { lat: -77.8, lon: 166.7 });
        assert_eq!((north.sun(JUNE_21), north.sun(DECEMBER_21)), (Sun::AlwaysLight, Sun::AlwaysDark));
        assert_eq!((south.sun(JUNE_21), south.sun(DECEMBER_21)), (Sun::AlwaysDark, Sun::AlwaysLight));
        for lat in [90.0, -90.0] {
            assert!(!matches!(Place { lat, lon: 0.0 }.sun(JUNE_21), Sun::Usual { .. }));
        }
    }
}
