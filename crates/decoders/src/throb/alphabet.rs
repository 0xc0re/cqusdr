//! Which tones stand for which character. Two tones at once, or one alone.

const NONE: u8 = 0;
/// Says that the next character is from the second alphabet of Throb.
pub const SHIFT: u8 = 1;
pub const IDLE: u8 = 2;

/// Tones counted from the lowest, twice the same for one alone.
#[rustfmt::skip]
const THROB: &[(usize, usize, u8)] = &[
    (4, 4, IDLE), (3, 5, SHIFT), (1, 6, b' '), (3, 4, b'a'), (0, 1, b'b'), (0, 2, b'c'), (0, 3, b'd'), (8, 8, b'e'),
    (0, 4, b'f'), (0, 5, b'g'), (0, 6, b'h'), (2, 6, b'i'), (0, 7, b'j'), (1, 2, b'k'), (1, 3, b'l'), (1, 7, b'm'),
    (1, 4, b'n'), (4, 5, b'o'), (1, 5, b'p'), (1, 8, b'q'), (2, 3, b'r'), (2, 4, b's'), (0, 8, b't'), (2, 5, b'u'),
    (7, 8, b'v'), (2, 7, b'w'), (2, 2, b'x'), (1, 1, b'y'), (0, 0, b'z'), (5, 8, b'0'), (2, 8, b'1'), (3, 6, b'2'),
    (3, 7, b'3'), (3, 8, b'4'), (4, 6, b'5'), (4, 7, b'6'), (4, 8, b'7'), (5, 6, b'8'), (5, 7, b'9'), (6, 7, b','),
    (6, 8, b'.'), (7, 7, b'\''), (6, 6, b'/'), (5, 5, b')'), (3, 3, b'('),
];
/// While nobody types, ThrobX sends its two spaces in turn.
#[rustfmt::skip]
const THROBX: &[(usize, usize, u8)] = &[
    (5, 10, b' '), (0, 5, b' '), (1, 5, b'a'), (1, 4, b'b'), (1, 6, b'c'), (1, 7, b'd'), (4, 5, b'e'), (1, 8, b'f'),
    (1, 9, b'g'), (3, 7, b'h'), (3, 5, b'i'), (1, 10, b'j'), (2, 3, b'k'), (2, 4, b'l'), (2, 5, b'm'), (5, 8, b'n'),
    (5, 9, b'o'), (2, 6, b'p'), (2, 7, b'q'), (2, 8, b'r'), (5, 7, b's'), (5, 6, b't'), (2, 9, b'u'), (2, 10, b'v'),
    (3, 4, b'w'), (3, 6, b'x'), (3, 8, b'y'), (3, 9, b'z'), (1, 3, b'0'), (0, 1, b'1'), (0, 2, b'2'), (0, 3, b'3'),
    (0, 4, b'4'), (0, 6, b'5'), (0, 7, b'6'), (0, 8, b'7'), (0, 9, b'8'), (1, 2, b'9'), (8, 9, b'!'), (6, 8, b'"'),
    (6, 7, b'#'), (4, 7, b'\''), (4, 10, b'('), (4, 9, b')'), (6, 9, b'+'), (3, 10, b','), (6, 10, b'-'), (4, 6, b'.'),
    (4, 8, b'/'), (7, 9, b':'), (7, 8, b';'), (9, 10, b'='), (7, 10, b'?'), (8, 10, b'@'),
];
const MOST: usize = 11;

#[derive(Debug, Clone)]
pub struct Alphabet {
    codes: [[u8; MOST]; MOST],
    pub tones: usize,
}

impl Alphabet {
    pub fn new(x: bool) -> Self {
        let mut codes = [[NONE; MOST]; MOST];
        for (a, b, code) in list(x) {
            codes[*a][*b] = *code;
            codes[*b][*a] = *code;
        }
        Self { codes, tones: if x { 11 } else { 9 } }
    }

    pub fn code(&self, a: usize, b: usize) -> Option<u8> {
        Some(self.codes[a][b]).filter(|c| *c != NONE)
    }
}

pub fn list(x: bool) -> &'static [(usize, usize, u8)] {
    if x { THROBX } else { THROB }
}

/// What a character of Throb means after [`SHIFT`].
pub fn shifted(code: u8) -> Option<char> {
    Some(match code {
        b'i' => '-',
        b't' => '?',
        b'm' => '@',
        IDLE => '\n',
        _ => return None,
    })
}
