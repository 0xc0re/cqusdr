//! Pictures: decoded, looked at, and always written anew as PNG, so nothing of the original file reaches a browser.

use crate::theme::Color;
use std::{collections::HashMap, io::Cursor};

const BIGGEST_SIDE: u32 = 2048;
/// What decoding one picture may need, in bytes.
const MOST_MEMORY: usize = 40 << 20;
/// Less than this can't be seen well enough to count.
const FAINT: u8 = 32;

#[derive(Debug, PartialEq, Eq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    /// Red, green, blue and opacity.
    rgba: Vec<u8>,
}

impl Pixels {
    pub fn read(file: &[u8]) -> Option<Self> {
        if file.starts_with(b"\x89PNG") {
            Self::read_png(file)
        } else {
            Self::read_xpm(std::str::from_utf8(file).ok()?)
        }
    }

    fn read_png(file: &[u8]) -> Option<Self> {
        let mut decoder = png::Decoder::new_with_limits(Cursor::new(file), png::Limits { bytes: MOST_MEMORY });
        decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
        decoder.set_ignore_text_chunk(true);
        decoder.set_ignore_iccp_chunk(true);
        let mut reader = decoder.read_info().ok()?;
        let (width, height) = reader.info().size();
        if !fits(width, height) {
            return None;
        }
        let mut data = vec![0; reader.output_buffer_size()?];
        let frame = reader.next_frame(&mut data).ok()?;
        data.truncate(frame.buffer_size());
        let rgba = match frame.color_type {
            png::ColorType::Rgba => data,
            png::ColorType::GrayscaleAlpha => {
                data.as_chunks().0.iter().flat_map(|&[gray, seen]| [gray, gray, gray, seen]).collect()
            }
            _ => return None,
        };
        (rgba.len() == width as usize * height as usize * 4).then_some(Self { width, height, rgba })
    }

    /// The other format of the time: a piece of C with a color for each letter.
    fn read_xpm(file: &str) -> Option<Self> {
        if !file.trim_start().starts_with("/* XPM */") {
            return None;
        }
        let mut lines = file.split('"').skip(1).step_by(2);
        let mut sizes = lines.next()?.split_whitespace().map(|n| n.parse::<u32>().ok());
        let (width, height, colors, letters) = (sizes.next()??, sizes.next()??, sizes.next()??, sizes.next()??);
        if !fits(width, height) || colors > 4096 || !(1..=4).contains(&letters) {
            return None;
        }
        let letters = letters as usize;
        let mut meaning = HashMap::new();
        for _ in 0..colors {
            let (letter, rest) = lines.next()?.split_at_checked(letters)?;
            // A color may be given for several kinds of screen; "c" is the one for color.
            let mut words = rest.split_whitespace().skip_while(|w| *w != "c");
            meaning.insert(letter.as_bytes(), words.nth(1).map_or([0; 4], xpm_color));
        }
        let mut rgba = Vec::new();
        for _ in 0..height {
            let row = lines.next()?.as_bytes().get(..width as usize * letters)?;
            for letter in row.chunks_exact(letters) {
                rgba.extend(meaning.get(letter)?);
            }
        }
        Some(Self { width, height, rgba })
    }

    pub fn to_png(&self) -> Option<Vec<u8>> {
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::High);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&self.rgba).ok()?;
        writer.finish().ok()?;
        Some(file)
    }

    /// The usual color of the middle, or none if it can be seen through.
    pub fn color(&self) -> Option<Color> {
        let middle = |size: u32| (size / 4) as usize..(size - size / 4) as usize;
        let mut counts = [[0_u32; 256]; 3];
        let mut all = 0;
        for y in middle(self.height) {
            for x in middle(self.width) {
                let at = (y * self.width as usize + x) * 4;
                if self.rgba[at + 3] > FAINT {
                    all += 1;
                    for (count, value) in counts.iter_mut().zip(&self.rgba[at..]) {
                        count[usize::from(*value)] += 1;
                    }
                }
            }
        }
        let median = |count: &[u32; 256]| {
            let mut seen = 0;
            count
                .iter()
                .position(|n| {
                    seen += n;
                    seen * 2 >= all
                })
                .unwrap_or(0) as u8
        };
        (all > 0).then(|| Color([median(&counts[0]), median(&counts[1]), median(&counts[2])]))
    }
}

fn fits(width: u32, height: u32) -> bool {
    (1..=BIGGEST_SIDE).contains(&width) && (1..=BIGGEST_SIDE).contains(&height)
}

fn xpm_color(name: &str) -> [u8; 4] {
    if let Some(digits) = name.strip_prefix('#').filter(|d| d.is_ascii() && !d.is_empty() && d.len() % 3 == 0) {
        let each = digits.len() / 3;
        // With more than two digits for each, the first two are enough.
        let part = |i: usize| u8::from_str_radix(&digits[i * each..i * each + each.min(2)], 16).unwrap_or(0);
        let scale = if each == 1 { 17 } else { 1 };
        return [part(0) * scale, part(1) * scale, part(2) * scale, 255];
    }
    match name.to_ascii_lowercase().as_str() {
        "none" => [0; 4],
        "black" => [0, 0, 0, 255],
        "white" => [255, 255, 255, 255],
        "red" => [255, 0, 0, 255],
        "green" => [0, 255, 0, 255],
        "blue" => [0, 0, 255, 255],
        "yellow" => [255, 255, 0, 255],
        _ => [128, 128, 128, 255],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_survives_being_written_anew() {
        let xpm = "/* XPM */ static char *x[] = { \"3 2 3 1\", \"  c None\", \". m white c #102030\", \"+ c #fff\", \".+ \", \"+..\" };";
        let picture = Pixels::read(xpm.as_bytes()).expect("a picture");
        assert_eq!(
            (picture.width, picture.height, &picture.rgba[..12]),
            (3, 2, &[16, 32, 48, 255, 255, 255, 255, 255, 0, 0, 0, 0][..])
        );
        let png = picture.to_png().expect("a file");
        assert_eq!(Pixels::read(&png), Some(picture));
    }

    #[test]
    fn broken_pictures_are_none() {
        let good = Pixels { width: 40, height: 40, rgba: vec![7; 6400] }.to_png().expect("a file");
        for cut in 0..good.len() - 12 {
            assert_eq!(Pixels::read(&good[..cut]), None, "{cut}");
        }
        let mut wide = good.clone();
        wide[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(Pixels::read(&wide), None);
        for xpm in [
            "",
            "/* XPM */",
            "/* XPM */ \"9999999 9 1 1\"",
            "/* XPM */ \"1 1 1 1\", \"é c red\"",
            "/* XPM */ \"1 1 0 1\", \".\"",
        ] {
            assert_eq!(Pixels::read(xpm.as_bytes()), None, "{xpm}");
        }
        assert_eq!(xpm_color("#zz"), [128, 128, 128, 255]);
        assert_eq!(xpm_color("#1234567890ab"), [0x12, 0x56, 0x90, 255]);
    }
}
