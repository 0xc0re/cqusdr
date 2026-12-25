//! 16-bit mono WAV files.

/// Loudest sample after scaling, leaving headroom.
const PEAK: f32 = 16_000.0;

/// Scaled so that the loudest sample fits well: decoders care about the
/// proportions, not the level.
pub fn from_audio(audio: &[f32], rate: u32) -> Vec<u8> {
    let peak = audio.iter().filter(|x| x.is_finite()).fold(0.0f32, |a, x| a.max(x.abs()));
    let gain = if peak > 0.0 { PEAK / peak } else { 0.0 };
    let size = audio.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + audio.len() * 2);
    out.extend(b"RIFF");
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    out.extend(audio.iter().flat_map(|x| ((x * gain) as i16).to_le_bytes()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_plain_header_and_scales() {
        let wav = from_audio(&[0.0, 0.5, -0.25, f32::NAN], 12_000);
        assert_eq!(wav.len(), 52);
        assert_eq!(&wav[24..28], &12_000u32.to_le_bytes());
        assert_eq!(&wav[46..48], &16_000i16.to_le_bytes());
        assert_eq!(&wav[48..50], &(-8_000i16).to_le_bytes());
        assert_eq!(&wav[50..52], &[0, 0]);
    }
}
