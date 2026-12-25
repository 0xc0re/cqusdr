//! Where digital radio is sent, and which of a block's many programs is meant.
//!
//! A block holds dozens of programs, all mixed together. The place inside
//! the block picks one: each step of [`STEP_HZ`] is another program.

/// A block reaches this far to each side.
pub const REACH_HZ: f64 = 768_000.0;
pub const STEP_HZ: f64 = 24_000.0;

/// The middles of blocks 5A to 13F in kHz, as given in EN 50248.
const BLOCKS: [f64; 38] = [
    174_928.0, 176_640.0, 178_352.0, 180_064.0, 181_936.0, 183_648.0, 185_360.0, 187_072.0, 188_928.0, 190_640.0,
    192_352.0, 194_064.0, 195_936.0, 197_648.0, 199_360.0, 201_072.0, 202_928.0, 204_640.0, 206_352.0, 208_064.0,
    209_936.0, 211_648.0, 213_360.0, 215_072.0, 216_928.0, 218_640.0, 220_352.0, 222_064.0, 223_936.0, 225_648.0,
    227_360.0, 229_072.0, 230_784.0, 232_496.0, 234_208.0, 235_776.0, 237_488.0, 239_200.0,
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub block_hz: f64,
    /// Counted from zero.
    pub program: u32,
}

/// None between and beyond the blocks.
pub fn place(freq_hz: f64) -> Option<Place> {
    let block_hz = BLOCKS.iter().map(|khz| khz * 1000.0).find(|hz| (freq_hz - hz).abs() < REACH_HZ)?;
    Some(Place { block_hz, program: ((freq_hz - block_hz + REACH_HZ) / STEP_HZ) as u32 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_picks_a_program() {
        let at = |khz: f64| place(khz * 1000.0).map(|p| (p.block_hz / 1000.0, p.program));
        assert_eq!(at(202_928.0 - 767.0), Some((202_928.0, 0)));
        assert_eq!(at(202_928.0 - 730.0), Some((202_928.0, 1)));
        assert_eq!(at(202_928.0 + 767.0), Some((202_928.0, 63)));
        for nowhere in [98_000.0, 174_000.0, 203_780.0, 240_000.0, f64::NAN, f64::INFINITY] {
            assert_eq!(at(nowhere), None, "{nowhere}");
        }
    }
}
