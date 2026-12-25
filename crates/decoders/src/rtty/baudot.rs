//! The five-bit teleprinter alphabet (ITA2), first bit sent is the lowest.

/// `~` marks codes that print nothing.
const LETTERS: &[u8; 32] = b"~E\nA SIU~DRJNFCKTZLWHYPQOBG~MXV~";
/// Figures as amateurs send them (the American set).
const HAM_FIGURES: &[u8; 32] = b"~3\n- ~87~$4',!:(5\")2#6019?&~./;~";
/// Figures of the international set used by commercial stations.
const ITA2_FIGURES: &[u8; 32] = b"~3\n- '87~~4~,~:(5+)2~6019?~~./=~";

const SPACE: usize = 4;
const TO_FIGURES: usize = 27;
const TO_LETTERS: usize = 31;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alphabet {
    Ham,
    International,
}

/// Remembers whether letters or figures are being sent.
#[derive(Debug, Clone)]
pub struct Reader {
    figures: &'static [u8; 32],
    shifted: bool,
}

impl Reader {
    pub fn new(alphabet: Alphabet) -> Self {
        let figures = if alphabet == Alphabet::Ham { HAM_FIGURES } else { ITA2_FIGURES };
        Self { figures, shifted: false }
    }

    pub fn push(&mut self, code: u8) -> Option<char> {
        let code = usize::from(code & 31);
        let c = if self.shifted { self.figures[code] } else { LETTERS[code] };
        match code {
            TO_FIGURES => self.shifted = true,
            // A lost "letters" code would garble all that follows, so a space
            // also returns to letters, as amateur equipment does.
            TO_LETTERS | SPACE => self.shifted = false,
            _ => {}
        }
        (c != b'~').then_some(char::from(c))
    }

    pub fn reset(&mut self) {
        self.shifted = false;
    }
}

/// Codes for a text, with shifts.
#[cfg(test)]
pub fn encode(text: &str, alphabet: Alphabet) -> Vec<u8> {
    let figures = Reader::new(alphabet).figures;
    let mut codes = Vec::new();
    let mut shifted = false;
    for c in text.to_uppercase().bytes() {
        let find = |set: &[u8; 32]| set.iter().position(|x| *x == c).map(|i| i as u8);
        let (code, figure) = match (find(LETTERS), find(figures)) {
            (Some(l), Some(_)) => (l, shifted),
            (Some(l), None) => (l, false),
            (None, Some(f)) => (f, true),
            _ => panic!("cannot send {c}"),
        };
        if figure != shifted {
            codes.push(if figure { TO_FIGURES } else { TO_LETTERS } as u8);
            shifted = figure;
        }
        codes.push(code);
        if usize::from(code) == SPACE {
            shifted = false;
        }
    }
    codes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_figures_and_unshift_on_space() {
        let text = "CQ DE TEST 599 599 K? 12:30/5";
        let mut reader = Reader::new(Alphabet::Ham);
        let got: String = encode(text, Alphabet::Ham).into_iter().filter_map(|c| reader.push(c)).collect();
        assert_eq!(got, text);
        let mut reader = Reader::new(Alphabet::Ham);
        // Figures, "5", space, then the code that is "5" in figures and "T" in letters.
        let got: String = [27, 16, 4, 16].into_iter().filter_map(|c| reader.push(c)).collect();
        assert_eq!(got, "5 T");
    }
}
