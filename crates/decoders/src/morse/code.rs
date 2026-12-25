//! International Morse code (ITU-R M.1677).

#[rustfmt::skip]
const CODES: &[(char, &str)] = &[
    ('A', ".-"), ('B', "-..."), ('C', "-.-."), ('D', "-.."), ('E', "."), ('F', "..-."), ('G', "--."),
    ('H', "...."), ('I', ".."), ('J', ".---"), ('K', "-.-"), ('L', ".-.."), ('M', "--"), ('N', "-."),
    ('O', "---"), ('P', ".--."), ('Q', "--.-"), ('R', ".-."), ('S', "..."), ('T', "-"), ('U', "..-"),
    ('V', "...-"), ('W', ".--"), ('X', "-..-"), ('Y', "-.--"), ('Z', "--.."),
    ('0', "-----"), ('1', ".----"), ('2', "..---"), ('3', "...--"), ('4', "....-"), ('5', "....."),
    ('6', "-...."), ('7', "--..."), ('8', "---.."), ('9', "----."),
    ('.', ".-.-.-"), (',', "--..--"), ('?', "..--.."), ('/', "-..-."), ('=', "-...-"), ('+', ".-.-."),
    ('-', "-....-"), ('(', "-.--."), (')', "-.--.-"), (':', "---..."), ('\'', ".----."), ('"', ".-..-."),
    ('@', ".--.-."),
];

pub const LONGEST: usize = 6;

/// `marks` holds true for each dash.
pub fn decode(marks: &[bool]) -> Option<char> {
    let same = |code: &str| code.len() == marks.len() && code.bytes().zip(marks).all(|(c, m)| (c == b'-') == *m);
    CODES.iter().find(|(_, code)| same(code)).map(|(c, _)| *c)
}

#[cfg(test)]
pub fn encode(c: char) -> Option<&'static str> {
    CODES.iter().find(|(x, _)| *x == c.to_ascii_uppercase()).map(|(_, code)| *code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_is_its_own() {
        for (c, code) in CODES {
            let marks: Vec<bool> = code.bytes().map(|b| b == b'-').collect();
            assert!(marks.len() <= LONGEST);
            assert_eq!(decode(&marks), Some(*c));
        }
        assert_eq!(decode(&[false; 6]), None);
    }
}
