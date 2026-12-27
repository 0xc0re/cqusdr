//! Reed-Solomon over bytes, first root zero, as IL2P uses it.

/// The most bytes added to a block.
pub const MOST_ADDED: usize = 16;

const fn tables() -> ([u8; 255], [u8; 256]) {
    let (mut power, mut log) = ([0; 255], [0; 256]);
    let (mut x, mut n) = (1u16, 0);
    while n < 255 {
        power[n] = x as u8;
        log[x as usize] = n as u8;
        x <<= 1;
        if x > 0xFF {
            // x^8 + x^4 + x^3 + x^2 + 1
            x ^= 0x11D;
        }
        n += 1;
    }
    (power, log)
}
static TABLES: ([u8; 255], [u8; 256]) = tables();

pub fn power(n: usize) -> u8 {
    TABLES.0[n % 255]
}

pub fn times(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 { 0 } else { power(usize::from(log(a)) + usize::from(log(b))) }
}

fn log(a: u8) -> u8 {
    TABLES.1[usize::from(a)]
}

/// `b` is not zero.
fn over(a: u8, b: u8) -> u8 {
    if a == 0 { 0 } else { power(usize::from(log(a)) + 255 - usize::from(log(b))) }
}

/// The value at `x`, the lowest term first.
fn value(terms: &[u8], x: u8) -> u8 {
    terms.iter().rev().fold(0, |sum, t| times(sum, x) ^ t)
}

/// Puts wrong bytes right, up to half as many as were `added` at the end. Returns how
/// many, or None if there are more, as far as can be told.
pub fn repair(block: &mut [u8], added: usize) -> Option<usize> {
    if block.len() > 255 || !(1..=MOST_ADDED).contains(&added) || block.len() <= added {
        return None;
    }
    let mut signs = [0; MOST_ADDED];
    for (n, sign) in signs[..added].iter_mut().enumerate() {
        *sign = block.iter().fold(0, |sum, b| times(sum, power(n)) ^ b);
    }
    let signs = &signs[..added];
    if signs.iter().all(|s| *s == 0) {
        return Some(0);
    }

    // The shortest recurrence behind the signs (Berlekamp and Massey).
    let mut places = [0; MOST_ADDED + 1];
    let mut older = places;
    (places[0], older[0]) = (1, 1);
    let (mut wrong, mut since, mut last) = (0, 1, 1);
    for n in 0..added {
        let off = (0..=wrong).fold(0, |sum, i| sum ^ times(places[i], signs[n - i]));
        if off == 0 {
            since += 1;
            continue;
        }
        let before = places;
        let factor = over(off, last);
        for i in since..=added {
            places[i] ^= times(factor, older[i - since]);
        }
        if 2 * wrong <= n {
            (wrong, older, last, since) = (n + 1 - wrong, before, off, 1);
        } else {
            since += 1;
        }
    }
    if wrong > added / 2 {
        return None;
    }

    let mut sizes = [0; MOST_ADDED];
    for (n, size) in sizes[..added].iter_mut().enumerate() {
        *size = (0..=n.min(wrong)).fold(0, |sum, i| sum ^ times(places[i], signs[n - i]));
    }
    let mut found = [(0, 0); MOST_ADDED / 2];
    let mut count = 0;
    let len = block.len();
    for at in 0..len {
        let away = len - 1 - at;
        let back = power(255 - away);
        if value(&places[..=wrong], back) != 0 {
            continue;
        }
        // The slope: only odd terms are left of it.
        let square = times(back, back);
        let slope = places[1..=wrong].chunks(2).rev().fold(0, |sum, two| times(sum, square) ^ two[0]);
        if slope == 0 || count == wrong {
            return None;
        }
        found[count] = (at, times(power(away), over(value(&sizes[..added], back), slope)));
        count += 1;
    }
    if count != wrong {
        return None;
    }
    found[..count].iter().for_each(|(at, by)| block[*at] ^= by);
    Some(count)
}
