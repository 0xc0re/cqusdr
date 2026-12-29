//! How numbers are written in what the listener is told.

use std::time::Duration;

/// Time that is left, never less than there is: `94 s`, `3 min`, `12 h`.
pub fn time(left: Duration) -> String {
    let s = left.as_millis().div_ceil(1000).max(1);
    match s {
        0..100 => format!("{s} s"),
        100..6000 => format!("{} min", s.div_ceil(60)),
        _ => format!("{} h", s.div_ceil(3600)),
    }
}

pub fn mhz(hz: f64) -> String {
    format!("{:.3}", hz / 1e6)
}

/// `1,240`
pub fn thousands(number: u32) -> String {
    match number {
        0..1000 => number.to_string(),
        _ => format!("{},{:03}", thousands(number / 1000), number % 1000),
    }
}

/// The first so many letters of what another site says.
pub fn cut(said: &str, letters: usize) -> String {
    match said.char_indices().nth(letters) {
        Some((at, _)) => format!("{}…", said[..at].trim_end()),
        None => said.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short_and_never_promise_too_much() {
        let said = [0, 1, 59, 99, 100, 180, 181, 5999, 6000, 12 * 3600].map(|s| time(Duration::from_secs(s)));
        assert_eq!(said, ["1 s", "1 s", "59 s", "99 s", "2 min", "3 min", "4 min", "100 min", "2 h", "12 h"]);
        assert_eq!(time(Duration::from_millis(1001)), "2 s");
        assert_eq!([0, 999, 1240, 1_000_005].map(thousands), ["0", "999", "1,240", "1,000,005"]);
        assert_eq!(mhz(7_185_000.0), "7.185");
        assert_eq!([cut("Voll", 4), cut("Übervoll", 4)], ["Voll", "Über…"]);
    }
}
